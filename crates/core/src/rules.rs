//! The rules a name or a line of text typed by a person must meet. Messages name the field,
//! because the window shows them beside it.

use crate::util::{invalid, is_unsafe_char};
use mirno_contracts::{ServiceError, defaults::Setup};

pub(crate) struct Rules<'a> {
    pub limits: &'a Setup,
}

impl Rules<'_> {
    /// Trimmed, not empty, not too long, no control or direction characters.
    pub(crate) fn text(
        &self,
        field: &str,
        value: &str,
        max: usize,
    ) -> Result<String, ServiceError> {
        let value = value.trim();
        if value.is_empty() {
            return Err(invalid(format!("Fill in the {field}.")));
        }
        if value.chars().count() > max {
            return Err(invalid(format!(
                "The {field} is longer than {max} characters."
            )));
        }
        if value.chars().any(is_unsafe_char) {
            return Err(invalid(format!(
                "The {field} contains a control or hidden character."
            )));
        }
        Ok(value.to_owned())
    }

    pub(crate) fn name(
        &self,
        field: &str,
        value: &str,
        max: usize,
    ) -> Result<String, ServiceError> {
        self.text(field, value, max)
    }

    pub(crate) fn identifier(&self, field: &str, value: &str) -> Result<String, ServiceError> {
        self.text(field, value, self.limits.identifier_max_chars)
    }
}
