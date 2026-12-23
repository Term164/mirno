use crate::util::Guard;
use mirno_contracts::{ArtifactId, ChartSpec, ResultId, ViewTicket};
use std::{collections::VecDeque, sync::Mutex};

/// What a ticket opens.
#[derive(Debug, Clone)]
pub(crate) struct Shown {
    pub result_id: ResultId,
    pub artifact_id: ArtifactId,
    pub version: u32,
    pub chart: Option<ChartSpec>,
}

/// The results one connection of a paired program shows, oldest first. A ticket only names a
/// result. Whether its rows may still be read is checked each time.
#[derive(Default)]
pub(crate) struct Views(Mutex<VecDeque<(ViewTicket, Shown)>>);

impl Views {
    /// Keeps `most` views. The oldest ones end.
    pub(crate) fn open(&self, shown: Shown, most: usize) -> ViewTicket {
        let ticket = ViewTicket::generate();
        let mut views = self.0.guard();
        views.push_back((ticket.clone(), shown));
        while views.len() > most {
            views.pop_front();
        }
        ticket
    }

    pub(crate) fn get(&self, ticket: &ViewTicket) -> Option<Shown> {
        let views = self.0.guard();
        views
            .iter()
            .find(|(known, _)| known == ticket)
            .map(|(_, shown)| shown.clone())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_oldest_view_ends_first() {
        let views = Views::default();
        let shown = |id: &str| Shown {
            result_id: id.into(),
            artifact_id: "art".into(),
            version: 1,
            chart: None,
        };
        let tickets: Vec<_> = ["a", "b", "c"]
            .map(|id| views.open(shown(id), 2))
            .into_iter()
            .collect();
        assert!(views.get(&tickets[0]).is_none());
        assert_eq!(views.get(&tickets[1]).unwrap().result_id, "b".into());
        assert_eq!(views.get(&tickets[2]).unwrap().result_id, "c".into());
    }
}
