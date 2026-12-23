use crate::util::Guard;
use mirno_contracts::{
    Actor, ArtifactId, Cell, GrantId, ResultColumn, ResultId, ResultPage, ResultSummary, TableRef,
    Target,
};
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
    pub columns: Vec<ResultColumn>,
    pub artifact: Option<(ArtifactId, u32)>,
    pub pages: BTreeMap<u32, PageMeta>,
    pub summary: Option<ResultSummary>,
}

struct StoredPage {
    rows: Arc<Vec<Vec<Cell>>>,
    weight: usize,
    tick: u64,
}

#[derive(Default)]
struct Inner {
    metas: HashMap<ResultId, ResultMeta>,
    order: VecDeque<ResultId>,
    pages: HashMap<(ResultId, u32), StoredPage>,
    lru: BTreeMap<u64, (ResultId, u32)>,
    bytes: usize,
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

/// Bounded in-memory store for raw rows. Least recently used pages go first.
pub(crate) struct ResultStore {
    budget: usize,
    /// Result handles kept after their pages are gone, so an evicted page can say "run again".
    handles_max: usize,
    inner: Mutex<Inner>,
}

impl ResultStore {
    pub(crate) fn new(budget: usize, handles_max: usize) -> Self {
        Self {
            budget,
            handles_max,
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

    pub(crate) fn put_page(
        &self,
        id: &ResultId,
        sequence: u32,
        first_row: u32,
        rows: Vec<Vec<Cell>>,
    ) {
        let weight = 64
            + rows
                .iter()
                .map(|row| 24 + row.iter().map(Cell::weight).sum::<usize>())
                .sum::<usize>();
        let mut inner = self.inner.guard();
        let Some(meta) = inner.metas.get_mut(id) else {
            return;
        };
        meta.pages.insert(sequence, PageMeta { first_row });
        inner.tick += 1;
        let tick = inner.tick;
        inner.lru.insert(tick, (id.clone(), sequence));
        inner.bytes += weight;
        inner.pages.insert(
            (id.clone(), sequence),
            StoredPage {
                rows: Arc::new(rows),
                weight,
                tick,
            },
        );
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
        let mut inner = self.inner.guard();
        let Some(meta) = inner.metas.get(id) else {
            return PageLookup::Unknown;
        };
        let Some(page_meta) = meta.pages.get(&sequence) else {
            return PageLookup::OutOfRange;
        };
        let first_row = page_meta.first_row;
        let key = (id.clone(), sequence);
        inner.tick += 1;
        let tick = inner.tick;
        let Some(stored) = inner.pages.get_mut(&key) else {
            return PageLookup::Expired;
        };
        let old_tick = std::mem::replace(&mut stored.tick, tick);
        let rows = stored.rows.as_ref().clone();
        inner.lru.remove(&old_tick);
        inner.lru.insert(tick, key);
        PageLookup::Found(ResultPage {
            result_id: id.clone(),
            sequence,
            first_row,
            rows,
        })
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
    fn evict(&mut self, tick: u64) {
        if let Some(key) = self.lru.remove(&tick)
            && let Some(page) = self.pages.remove(&key)
        {
            self.bytes = self.bytes.saturating_sub(page.weight);
        }
    }

    fn drop_result(&mut self, id: &ResultId) {
        if let Some(meta) = self.metas.remove(id) {
            for seq in meta.pages.keys() {
                if let Some(page) = self.pages.remove(&(id.clone(), *seq)) {
                    self.bytes = self.bytes.saturating_sub(page.weight);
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

    fn rows(n: usize) -> Vec<Vec<Cell>> {
        (0..n)
            .map(|i| vec![Cell::text(format!("value-{i:040}"))])
            .collect()
    }

    #[test]
    fn evicts_least_recently_used_page_and_reports_expired() {
        let store = ResultStore::new(3000, 8);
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
    fn reading_a_page_keeps_it_longer() {
        let store = ResultStore::new(2000, 8);
        let id = ResultId::from("res_1");
        store.begin(meta("res_1"));
        store.put_page(&id, 0, 0, rows(8));
        store.put_page(&id, 1, 8, rows(8));
        assert!(matches!(store.get_page(&id, 0), PageLookup::Found(_)));
        store.put_page(&id, 2, 16, rows(8));
        assert!(matches!(store.get_page(&id, 0), PageLookup::Found(_)));
        assert!(matches!(store.get_page(&id, 1), PageLookup::Expired));
    }
}
