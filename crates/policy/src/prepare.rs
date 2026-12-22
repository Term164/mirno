//! Everything that happens before the tree is walked: size checks, a lexical review of the raw
//! text, parameter counting and parsing.

use mirno_contracts::{Dialect, ErrorCode, ServiceError};
use sqlparser::ast::Statement;
use sqlparser::dialect::{Dialect as SqlDialect, MySqlDialect, PostgreSqlDialect, SQLiteDialect};
use sqlparser::parser::{Parser, ParserError};
use sqlparser::tokenizer::{Token, Tokenizer, Whitespace};

use crate::functions;
use crate::limits::{
    MAX_NESTING, MAX_PARAMETERS, MAX_STATEMENT_BYTES, MAX_TOKENS, WORKER_STACK_BYTES,
};
use crate::scan::scan;
use crate::walk::{catalog_cast, is_catalog_type};

pub(crate) fn sql_dialect(dialect: Dialect) -> Box<dyn SqlDialect> {
    match dialect {
        Dialect::Sqlite => Box::new(SQLiteDialect {}),
        Dialect::Postgres => Box::new(PostgreSqlDialect {}),
        Dialect::Mysql => Box::new(MySqlDialect {}),
    }
}

/// What the lexical review found.
pub(crate) struct Review {
    /// Highest placeholder index.
    pub parameters: u32,
    /// First keyword of the text, upper case. Empty when the text starts with anything else.
    pub lead: String,
    /// `INTO`, `OUTFILE` or `DUMPFILE` appeared outside quotes.
    pub writes_out: Option<&'static str>,
    /// A row-locking clause (`FOR UPDATE`, `FOR SHARE`, `LOCK IN SHARE MODE`) appeared outside quotes.
    pub locks: bool,
    /// `:=` appeared outside quotes.
    pub assigns: bool,
    /// A placeholder that has a name instead of a position.
    pub named_parameter: bool,
    /// Every name the statement spells, in any position, as PostgreSQL reads it. Empty for the
    /// other engines.
    pub identifiers: Vec<String>,
    /// Names after a dot that may be a call. Empty for the other engines.
    pub after_dot: Vec<String>,
}

pub(crate) fn not_understood(message: impl Into<String>) -> ServiceError {
    ServiceError::new(ErrorCode::SqlNotUnderstood, message)
}

pub(crate) fn not_read_only(message: impl Into<String>) -> ServiceError {
    ServiceError::new(ErrorCode::SqlNotReadOnly, message)
}

fn parse_failure(error: &ParserError) -> ServiceError {
    match error {
        ParserError::RecursionLimitExceeded => {
            not_understood("The statement is nested too deeply to check, so it was refused.")
        }
        other => {
            let text = other.to_string();
            let place = text
                .rfind(" at Line: ")
                .map(|at| text[at + 4..].trim().to_owned());
            match place {
                Some(place) => {
                    not_understood(format!("The SQL could not be understood ({place})."))
                }
                None => not_understood("The SQL could not be understood."),
            }
        }
    }
}

/// Runs `work` on a thread with a large stack. Deeply left-leaning expressions are bounded by the
/// token limit, and this stack is sized to hold the deepest of them. A panic or a failure to start
/// the thread becomes a refusal.
pub(crate) fn on_worker<T: Send>(work: impl FnOnce() -> T + Send) -> Result<T, ServiceError> {
    let refusal = || {
        ServiceError::new(
            ErrorCode::Internal,
            "The SQL could not be checked, so it was refused.",
        )
    };
    std::thread::scope(|scope| {
        let handle = std::thread::Builder::new()
            .name("mirno-policy".into())
            .stack_size(WORKER_STACK_BYTES)
            .spawn_scoped(scope, work)
            .map_err(|_| refusal())?;
        handle.join().map_err(|_| refusal())
    })
}

fn placeholder_index(text: &str) -> Option<u32> {
    let digits = text.strip_prefix(['?', '$'])?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// Refuses text whose length or lexical form already rules out a reliable reading.
fn refuse_unreliable_text(dialect: Dialect, sql: &str) -> Result<(), ServiceError> {
    if sql.len() > MAX_STATEMENT_BYTES {
        return Err(too_long());
    }
    if sql.contains('\0') {
        return Err(not_understood(
            "The text contains a null character, so it was refused.",
        ));
    }
    let scanned = scan(dialect, sql);
    if let Some(what) = scanned.lexer_difference {
        return Err(not_understood(format!(
            "The text uses {what}, which the server may read differently from this check, so it was refused."
        )));
    }
    if scanned.executable_comment {
        return Err(server_runs_comment());
    }
    Ok(())
}

fn too_long() -> ServiceError {
    not_understood("The statement is too long to check, so it was refused.")
}

fn server_runs_comment() -> ServiceError {
    not_understood(
        "A comment that the server would run as SQL (/*! or /*+) was found, so the statement was refused.",
    )
}

fn tokenize(dialect: Dialect, sql: &str) -> Result<Vec<Token>, ServiceError> {
    let tokens = Tokenizer::new(sql_dialect(dialect).as_ref(), sql)
        .tokenize()
        .map_err(|_| not_understood("The SQL has an unfinished string, comment or quoted name."))?;
    let significant = tokens
        .iter()
        .filter(|t| !matches!(t, Token::Whitespace(_)))
        .count();
    if significant > MAX_TOKENS {
        return Err(too_long());
    }
    Ok(tokens)
}

/// Reads the statement token by token, remembering the few words that came just before.
struct TokenReader {
    dialect: Dialect,
    review: Review,
    lead_found: bool,
    previous_colon: bool,
    /// The last two unquoted words, the latest one second.
    recent: [String; 2],
}

impl TokenReader {
    fn read(&mut self, token: &Token) -> Result<(), ServiceError> {
        match token {
            Token::Whitespace(Whitespace::MultiLineComment(comment))
                if self.dialect == Dialect::Mysql
                    && (comment.starts_with(['!', '+']) || comment.starts_with("M!")) =>
            {
                return Err(server_runs_comment());
            }
            Token::Whitespace(_) | Token::LParen => return Ok(()),
            Token::Word(word) if word.quote_style.is_none() => self.word(&word.value),
            Token::Assignment => self.review.assigns = true,
            Token::Placeholder(text) => self.placeholder(text),
            _ => {}
        }
        if self.dialect == Dialect::Sqlite {
            self.sqlite_parameter_name(token);
        }
        self.lead_found = true;
        Ok(())
    }

    fn word(&mut self, word: &str) {
        let upper = word.to_ascii_uppercase();
        let writes_out = match upper.as_str() {
            "INTO" => Some("INTO"),
            "OUTFILE" => Some("INTO OUTFILE"),
            "DUMPFILE" => Some("INTO DUMPFILE"),
            _ => None,
        };
        self.review.writes_out = self.review.writes_out.or(writes_out);

        // FOR UPDATE, FOR SHARE, FOR NO KEY UPDATE, FOR KEY SHARE and LOCK IN SHARE MODE.
        let [before, last] = &self.recent;
        let locks = match upper.as_str() {
            "UPDATE" | "SHARE" | "NO" | "KEY" => last == "FOR",
            "MODE" => before == "IN" && last == "SHARE",
            _ => false,
        };
        self.review.locks |= locks;

        if !self.lead_found {
            self.review.lead.clone_from(&upper);
        }
        self.recent = [std::mem::take(&mut self.recent[1]), upper];
    }

    fn placeholder(&mut self, text: &str) {
        let count = &mut self.review.parameters;
        let index = placeholder_index(text);
        match (self.dialect, text, index) {
            // In PostgreSQL a single `?` is an operator, not a parameter.
            (Dialect::Postgres, "?", _) => {}
            (Dialect::Sqlite | Dialect::Mysql, "?", _) => *count = count.saturating_add(1),
            (Dialect::Postgres, _, Some(index)) if text.starts_with('$') => {
                *count = (*count).max(index);
            }
            (Dialect::Sqlite, _, Some(index)) if text.starts_with('?') => {
                *count = (*count).max(index);
            }
            _ => self.review.named_parameter = true,
        }
    }

    /// SQLite also names parameters with `:name` and `@name`.
    fn sqlite_parameter_name(&mut self, token: &Token) {
        let after_colon =
            self.previous_colon && matches!(token, Token::Word(_) | Token::Number(_, _));
        if after_colon || matches!(token, Token::AtSign) {
            self.review.named_parameter = true;
        }
        self.previous_colon = matches!(token, Token::Colon);
    }
}

pub(crate) fn review(dialect: Dialect, sql: &str) -> Result<Review, ServiceError> {
    refuse_unreliable_text(dialect, sql)?;
    let tokens = tokenize(dialect, sql)?;
    let (identifiers, after_dot) = if dialect == Dialect::Postgres {
        postgres_names(&tokens)?
    } else {
        (Vec::new(), Vec::new())
    };
    let mut reader = TokenReader {
        dialect,
        review: Review {
            parameters: 0,
            lead: String::new(),
            writes_out: None,
            locks: false,
            assigns: false,
            named_parameter: false,
            identifiers,
            after_dot,
        },
        lead_found: false,
        previous_colon: false,
        recent: [String::new(), String::new()],
    };
    for token in &tokens {
        reader.read(token)?;
    }
    if reader.review.parameters > MAX_PARAMETERS {
        return Err(not_understood(
            "The statement uses more parameters than are supported.",
        ));
    }
    Ok(reader.review)
}

/// Longest identifier PostgreSQL keeps. It cuts longer names to this many bytes, back to the
/// start of the character it would split. Mirno only gives agents access to UTF-8 databases, where
/// that is what the server does and where it folds the letters A to Z and nothing else.
const POSTGRES_NAME_BYTES: usize = 63;

/// The name as PostgreSQL stores it: unquoted words folded to lower case, quoted ones kept, both
/// cut to the length PostgreSQL keeps.
fn postgres_name(word: &sqlparser::tokenizer::Word) -> String {
    let mut name = if word.quote_style.is_some() {
        word.value.clone()
    } else {
        word.value.to_ascii_lowercase()
    };
    if name.len() > POSTGRES_NAME_BYTES {
        let mut end = POSTGRES_NAME_BYTES;
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        name.truncate(end);
    }
    name
}

/// Every word of the statement, keywords included, however it is used, and the words after a dot.
///
/// The parser has a node for each special form (`ceil(x)`, `SUBSTRING(x FROM 1)`), and a form it
/// does not know would go unseen, so the driver compares these names with the functions of the
/// connection's schema instead of relying on what the tree shows.
///
/// `x.f` is a column of `x`. When `x` has no such column, PostgreSQL reads it as the call `f(x)`,
/// for a table's row, for a value (`(1).pg_sleep`) and for the whole row that a function in `FROM`
/// returns. The tree shows no call, so the words after a dot are reported separately, for the
/// driver to compare with the real columns and functions. A name followed by `(` is a call the
/// tree shows, and a name of an approved function that reads one value cannot reach anything the
/// statement could not read, so both are left out.
fn postgres_names(tokens: &[Token]) -> Result<(Vec<String>, Vec<String>), ServiceError> {
    let mut names: Vec<String> = Vec::new();
    let mut after_dot: Vec<String> = Vec::new();
    let significant: Vec<(usize, &Token)> = tokens
        .iter()
        .enumerate()
        .filter(|(_, token)| !matches!(token, Token::Whitespace(_)))
        .collect();
    for (position, (raw, token)) in significant.iter().enumerate() {
        let Token::Word(word) = token else { continue };
        let at = |offset: isize| {
            position
                .checked_add_signed(offset)
                .and_then(|index| significant.get(index))
                .map(|(_, token)| *token)
        };
        if word.quote_style.is_none()
            && word.value.eq_ignore_ascii_case("u")
            && matches!(tokens.get(raw + 1), Some(Token::Ampersand))
            && matches!(tokens.get(raw + 2), Some(Token::Word(w)) if w.quote_style == Some('"'))
        {
            return Err(not_understood(
                "A name written as U&\"...\" is not supported, so the statement was refused.",
            ));
        }
        let name = postgres_name(word);
        let dotted = matches!(at(-1), Some(Token::Period));
        // `x.t` is also the cast of `x` to the type `t`.
        if dotted && is_catalog_type(&name) {
            return Err(catalog_cast());
        }
        if dotted
            && !matches!(at(1), Some(Token::LParen))
            && !functions::reads_one_value(&name)
            && !after_dot.contains(&name)
        {
            after_dot.push(name.clone());
        }
        if !names.contains(&name) {
            names.push(name);
        }
    }
    Ok((names, after_dot))
}

/// Parses exactly one statement. More than one is refused as such.
pub(crate) fn parse_single(dialect: Dialect, sql: &str) -> Result<Statement, ServiceError> {
    let parser_dialect = sql_dialect(dialect);
    let mut statements = Parser::new(parser_dialect.as_ref())
        .with_recursion_limit(MAX_NESTING)
        .try_with_sql(sql)
        .and_then(|mut parser| parser.parse_statements())
        .map_err(|e| parse_failure(&e))?;
    match statements.len() {
        0 => Err(not_understood("There is no SQL statement to check.")),
        1 => Ok(statements.remove(0)),
        _ => Err(ServiceError::new(
            ErrorCode::SqlMultipleStatements,
            "Only one statement can run at a time. This text has more than one.",
        )),
    }
}
