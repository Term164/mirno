use crate::util::Guard;
use mirno_contracts::{
    Actor, ArtifactId, Cell, GrantId, ResultColumn, ResultId, ResultPage, ResultSummary, TableRef,
    Target,
};
use mirno_drivers::RowBatch;
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::{Arc, Mutex},
};

#[derive(Debug, Clone)]
pub(crate) struct PageMeta {
    pub first_row: u32,
}

#[derive(Debug, Clone)]
pub(crate) struct ResultMeta {
    pub result_id: ResultId,
    pub owner: Actor,
    pub grant_ids: Vec<GrantId>,
    pub target: Target,
    pub tables: Vec<TableRef>,
    /// The statement that gave the rows.
    pub sql: String,
    pub columns: Vec<ResultColumn>,
    pub artifact: Option<(ArtifactId, u32)>,
    pub pages: BTreeMap<u32, PageMeta>,
    pub summary: Option<ResultSummary>,
}

/// By row and column of a page.
type LongValues = HashMap<(usize, usize), String>;

/// The rows of one page and the whole text of its cells that are cut.
pub(crate) struct KeptPage {
    pub rows: Arc<Vec<Vec<Cell>>>,
    pub long: Arc<LongValues>,
}

struct StoredPage {
    rows: Arc<Vec<Vec<Cell>>>,
    /// The whole text of cells that are cut in `rows`, by row and column.
    long: Arc<LongValues>,
    weight: usize,
    tick: u64,
    /// Read by a paired program.
    of_program: bool,
}

#[derive(Default)]
struct Inner {
    metas: HashMap<ResultId, ResultMeta>,
    order: VecDeque<ResultId>,
    pages: HashMap<(ResultId, u32), StoredPage>,
    lru: BTreeMap<u64, (ResultId, u32)>,
    bytes: usize,
    /// The part of `bytes` that paired programs read.
    program_bytes: usize,
    tick: u64,
}

pub(crate) enum PageLookup {
    Found(ResultPage),
    /// The handle is known but the page was evicted.
    Expired,
    /// The handle is not known, for example after a restart.
    Unknown,
    OutOfRange,
}

/// A page as it is kept, before anything of it is copied.
enum Read<'a> {
    Page {
        first_row: u32,
        rows: &'a [Vec<Cell>],
    },
    Expired,
    Unknown,
    OutOfRange,
}

pub(crate) enum ValueLookup {
    Found(String),
    /// The cell is cut, and its whole text of this many bytes was not kept.
    NotKept(u64),
    /// The page is gone.
    Expired,
    /// There is no such cell, or it is not cut.
    NotCut,
}

/// What a stored page weighs beyond its cells.
#[derive(Clone, Copy)]
pub(crate) struct Overhead {
    pub page: usize,
    pub row: usize,
}

/// Bounded in-memory store for raw rows. Least recently used pages go first.
pub(crate) struct ResultStore {
    budget: usize,
    /// How much of it paired programs get, so they cannot push out what a person looks at.
    program_budget: usize,
    /// Result handles kept after their pages are gone, so an evicted page can say "run again".
    handles_max: usize,
    overhead: Overhead,
    inner: Mutex<Inner>,
}

impl ResultStore {
    pub(crate) fn new(
        budget: usize,
        program_budget: usize,
        handles_max: usize,
        overhead: Overhead,
    ) -> Self {
        Self {
            budget,
            program_budget,
            handles_max,
            overhead,
            inner: Mutex::new(Inner::default()),
        }
    }

    pub(crate) fn begin(&self, meta: ResultMeta) {
        let mut inner = self.inner.guard();
        inner.order.push_back(meta.result_id.clone());
        inner.metas.insert(meta.result_id.clone(), meta);
        while inner.order.len() > self.handles_max {
            if let Some(old) = inner.order.pop_front() {
                inner.drop_result(&old);
            }
        }
    }

    pub(crate) fn put_page(&self, id: &ResultId, sequence: u32, first_row: u32, batch: RowBatch) {
        let RowBatch { rows, long } = batch;
        let weight = self.overhead.page
            + rows
                .iter()
                .map(|row| self.overhead.row + row.iter().map(Cell::weight).sum::<usize>())
                .sum::<usize>()
            + long.iter().map(|value| value.text.len()).sum::<usize>();
        let mut inner = self.inner.guard();
        let Some(meta) = inner.metas.get_mut(id) else {
            return;
        };
        let of_program = meta.owner.client_id().is_some();
        meta.pages.insert(sequence, PageMeta { first_row });
        inner.tick += 1;
        let tick = inner.tick;
        inner.lru.insert(tick, (id.clone(), sequence));
        inner.bytes += weight;
        if of_program {
            inner.program_bytes += weight;
        }
        inner.pages.insert(
            (id.clone(), sequence),
            StoredPage {
                rows: Arc::new(rows),
                long: Arc::new(
                    long.into_iter()
                        .map(|value| ((value.row, value.column), value.text))
                        .collect(),
                ),
                weight,
                tick,
                of_program,
            },
        );
        while inner.program_bytes > self.program_budget {
            let of_program = |key| inner.pages.get(key).is_some_and(|page| page.of_program);
            let Some((&oldest, _)) = inner.lru.iter().find(|(_, key)| of_program(*key)) else {
                break;
            };
            inner.evict(oldest);
        }
        while inner.bytes > self.budget {
            let Some((&oldest, _)) = inner.lru.iter().next() else {
                break;
            };
            inner.evict(oldest);
        }
    }

    pub(crate) fn finish(&self, id: &ResultId, summary: ResultSummary) {
        if let Some(meta) = self.inner.guard().metas.get_mut(id) {
            meta.summary = Some(summary);
        }
    }

    pub(crate) fn meta(&self, id: &ResultId) -> Option<ResultMeta> {
        self.inner.guard().metas.get(id).cloned()
    }

    pub(crate) fn get_page(&self, id: &ResultId, sequence: u32) -> PageLookup {
        match self.inner.guard().read(id, sequence) {
            Read::Page { first_row, rows } => PageLookup::Found(ResultPage {
                result_id: id.clone(),
                sequence,
                first_row,
                rows: rows.to_vec(),
            }),
            Read::Expired => PageLookup::Expired,
            Read::Unknown => PageLookup::Unknown,
            Read::OutOfRange => PageLookup::OutOfRange,
        }
    }

    /// The whole text of a cell that is cut in its page. The row is counted over the whole result.
    pub(crate) fn whole_value(&self, id: &ResultId, row: u32, column: usize) -> ValueLookup {
        let inner = self.inner.guard();
        let Some((sequence, row)) = inner.locate(id, row) else {
            return ValueLookup::NotCut;
        };
        let Some(page) = inner.pages.get(&(id.clone(), sequence)) else {
            return ValueLookup::Expired;
        };
        let cell = page.rows.get(row).and_then(|cells| cells.get(column));
        let Some(Cell::Text {
            truncated: true,
            bytes,
            ..
        }) = cell
        else {
            return ValueLookup::NotCut;
        };
        page.long
            .get(&(row, column))
            .map_or(ValueLookup::NotKept(*bytes), |text| {
                ValueLookup::Found(text.clone())
            })
    }

    /// One row, counted over the whole result. `None` when it is not kept or never was.
    pub(crate) fn row(&self, id: &ResultId, index: u32) -> Option<Vec<Cell>> {
        let mut inner = self.inner.guard();
        let (sequence, at) = inner.locate(id, index)?;
        let Read::Page { rows, .. } = inner.read(id, sequence) else {
            return None;
        };
        rows.get(at).cloned()
    }

    /// Every page in order. `None` when one of them is gone.
    pub(crate) fn pages(&self, id: &ResultId) -> Option<Vec<KeptPage>> {
        let inner = self.inner.guard();
        let kept = |sequence: &u32| {
            let page = inner.pages.get(&(id.clone(), *sequence))?;
            Some(KeptPage {
                rows: Arc::clone(&page.rows),
                long: Arc::clone(&page.long),
            })
        };
        inner.metas.get(id)?.pages.keys().map(kept).collect()
    }

    /// True while every page of the result can still be fetched.
    pub(crate) fn is_available(&self, id: &ResultId) -> bool {
        let inner = self.inner.guard();
        inner.metas.get(id).is_some_and(|meta| {
            meta.pages
                .keys()
                .all(|seq| inner.pages.contains_key(&(id.clone(), *seq)))
        })
    }

    #[cfg(test)]
    pub(crate) fn bytes(&self) -> usize {
        self.inner.guard().bytes
    }
}

impl Inner {
    /// One page, which now counts as the last one that was used.
    fn read(&mut self, id: &ResultId, sequence: u32) -> Read<'_> {
        let Some(meta) = self.metas.get(id) else {
            return Read::Unknown;
        };
        let Some(PageMeta { first_row }) = meta.pages.get(&sequence).cloned() else {
            return Read::OutOfRange;
        };
        let key = (id.clone(), sequence);
        let Some(stored) = self.pages.get_mut(&key) else {
            return Read::Expired;
        };
        self.tick += 1;
        self.lru
            .remove(&std::mem::replace(&mut stored.tick, self.tick));
        self.lru.insert(self.tick, key);
        Read::Page {
            first_row,
            rows: &stored.rows,
        }
    }

    /// The page of a row that is counted over the whole result, and its place in that page.
    fn locate(&self, id: &ResultId, row: u32) -> Option<(u32, usize)> {
        let pages = &self.metas.get(id)?.pages;
        let mut before = pages.iter().filter(|(_, page)| page.first_row <= row);
        let (sequence, page) = before.next_back()?;
        let at = usize::try_from(row.checked_sub(page.first_row)?).ok()?;
        Some((*sequence, at))
    }

    fn evict(&mut self, tick: u64) {
        if let Some(key) = self.lru.remove(&tick)
            && let Some(page) = self.pages.remove(&key)
        {
            self.forget(&page);
        }
    }

    fn forget(&mut self, page: &StoredPage) {
        self.bytes = self.bytes.saturating_sub(page.weight);
        if page.of_program {
            self.program_bytes = self.program_bytes.saturating_sub(page.weight);
        }
    }

    fn drop_result(&mut self, id: &ResultId) {
        if let Some(meta) = self.metas.remove(id) {
            for seq in meta.pages.keys() {
                if let Some(page) = self.pages.remove(&(id.clone(), *seq)) {
                    self.forget(&page);
                    self.lru.remove(&page.tick);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirno_contracts::{ColumnType, Target};
    use mirno_drivers::LongValue;

    fn meta(id: &str) -> ResultMeta {
        ResultMeta {
            result_id: ResultId::from(id),
            owner: Actor::Person,
            grant_ids: vec![],
            target: Target {
                project_id: "p".into(),
                connection_id: "c".into(),
                revision: 1,
                database: "main".into(),
                schema: None,
            },
            tables: vec![],
            sql: "SELECT a FROM t".into(),
            columns: vec![ResultColumn {
                id: "c0".into(),
                name: "a".into(),
                column_type: ColumnType::Text,
                database_type: "TEXT".into(),
            }],
            artifact: None,
            pages: BTreeMap::new(),
            summary: None,
        }
    }

    const OVERHEAD: Overhead = Overhead { page: 64, row: 24 };

    fn rows(n: usize) -> RowBatch {
        RowBatch {
            rows: (0..n)
                .map(|i| vec![Cell::text(format!("value-{i:040}"))])
                .collect(),
            long: Vec::new(),
        }
    }

    #[test]
    fn the_whole_text_of_a_cut_cell_is_found_counts_and_goes_with_its_page() {
        let store = ResultStore::new(10_000, 10_000, 8, OVERHEAD);
        let id = ResultId::from("r");
        store.begin(meta("r"));
        let cut = || Cell::Text {
            v: "aa".into(),
            truncated: true,
            bytes: 500,
        };
        let batch = RowBatch {
            rows: vec![vec![cut(), cut()], vec![Cell::int(2), cut()]],
            long: vec![LongValue {
                row: 0,
                column: 1,
                text: "a".repeat(500),
            }],
        };
        store.put_page(&id, 0, 0, rows(3));
        store.put_page(&id, 1, 3, batch);
        assert!(store.bytes() > 500);
        let at = |row, column| store.whole_value(&id, row, column);
        assert!(matches!(at(3, 1), ValueLookup::Found(text) if text.len() == 500));
        assert!(matches!(at(3, 0), ValueLookup::NotKept(500)));
        assert!(matches!(at(4, 0), ValueLookup::NotCut));
        assert!(matches!(at(0, 0), ValueLookup::NotCut));
        assert!(matches!(at(99, 9), ValueLookup::NotCut));
        store.put_page(&id, 2, 5, rows(150));
        assert!(matches!(at(3, 1), ValueLookup::Expired));
    }

    #[test]
    fn evicts_least_recently_used_page_and_reports_expired() {
        let store = ResultStore::new(3000, 3000, 8, OVERHEAD);
        let id = ResultId::from("res_1");
        store.begin(meta("res_1"));
        for seq in 0..4 {
            store.put_page(&id, seq, seq * 10, rows(10));
        }
        assert!(store.bytes() <= 3000);
        assert!(matches!(store.get_page(&id, 0), PageLookup::Expired));
        assert!(matches!(store.get_page(&id, 3), PageLookup::Found(_)));
        assert!(matches!(store.get_page(&id, 9), PageLookup::OutOfRange));
        assert!(!store.is_available(&id));
        assert!(matches!(
            store.get_page(&ResultId::from("res_x"), 0),
            PageLookup::Unknown
        ));
    }

    #[test]
    fn a_row_is_found_by_its_place_in_the_whole_result() {
        let store = ResultStore::new(1_000_000, 1_000_000, 8, OVERHEAD);
        let id = ResultId::from("res_1");
        store.begin(meta("res_1"));
        store.put_page(&id, 0, 0, rows(3));
        store.put_page(&id, 1, 3, rows(2));
        let wanted = |place: usize| Some(rows(3).rows.remove(place));
        assert_eq!(store.row(&id, 2), wanted(2));
        assert_eq!(store.row(&id, 3), wanted(0));
        assert_eq!(store.row(&id, 5), None);
        assert_eq!(store.row(&ResultId::from("res_x"), 0), None);
    }

    #[test]
    fn reading_a_page_keeps_it_longer() {
        let store = ResultStore::new(2000, 2000, 8, OVERHEAD);
        let id = ResultId::from("res_1");
        store.begin(meta("res_1"));
        store.put_page(&id, 0, 0, rows(8));
        store.put_page(&id, 1, 8, rows(8));
        assert!(matches!(store.get_page(&id, 0), PageLookup::Found(_)));
        store.put_page(&id, 2, 16, rows(8));
        assert!(matches!(store.get_page(&id, 0), PageLookup::Found(_)));
        assert!(matches!(store.get_page(&id, 1), PageLookup::Expired));
    }

    #[test]
    fn a_program_pushes_out_its_own_rows_and_not_those_of_a_person() {
        let store = ResultStore::new(10_000, 2000, 8, OVERHEAD);
        let (person, program) = (ResultId::from("res_1"), ResultId::from("res_2"));
        store.begin(meta("res_1"));
        store.begin(ResultMeta {
            owner: Actor::ExternalClient {
                client_id: "cli".into(),
                session_id: "ses".into(),
                name: "Editor".into(),
            },
            ..meta("res_2")
        });
        store.put_page(&person, 0, 0, rows(8));
        let mine = store.bytes();
        for seq in 0..20 {
            store.put_page(&program, seq, seq * 8, rows(8));
        }
        assert!(store.is_available(&person));
        assert!(matches!(store.get_page(&program, 0), PageLookup::Expired));
        assert!(matches!(store.get_page(&program, 19), PageLookup::Found(_)));
        assert!(store.bytes() <= mine + 2000);
    }
}
