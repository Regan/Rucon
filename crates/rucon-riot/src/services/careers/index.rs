use super::{CachedMatch, Lru};
use std::{collections::HashMap, sync::Arc};

/// Each undirected pair counts the matches that still support the link.
/// Lookups need no allocations and never scan the match cache.
pub(super) struct MatchIndex {
    matches: Lru<String, Arc<CachedMatch>>,
    pairs: HashMap<Arc<str>, HashMap<Arc<str>, usize>>,
}

impl MatchIndex {
    pub(super) fn new(limit: usize) -> Self {
        Self {
            matches: Lru::new(limit),
            pairs: HashMap::new(),
        }
    }

    pub(super) fn get(&mut self, id: &str) -> Option<&CachedMatch> {
        self.matches.get(id).map(AsRef::as_ref)
    }

    pub(super) fn snapshot(&self) -> Vec<(String, Arc<CachedMatch>)> {
        self.matches
            .iter_oldest_first()
            .into_iter()
            .map(|(id, m)| (id.clone(), m.clone()))
            .collect()
    }

    pub(super) fn insert(&mut self, id: String, entry: CachedMatch) {
        let entry = Arc::new(entry);
        if let Some((_, old)) = self.matches.insert(id, entry.clone()) {
            self.update_pairs(&old, false);
        }
        self.update_pairs(&entry, true);
    }

    fn update_pairs(&mut self, entry: &CachedMatch, add: bool) {
        for (a, party) in &entry.parties {
            for (b, other) in &entry.parties {
                if a >= b || party.is_empty() || party != other {
                    continue;
                }
                if add {
                    *self
                        .pairs
                        .entry(a.clone())
                        .or_default()
                        .entry(b.clone())
                        .or_default() += 1;
                } else if let Some(links) = self.pairs.get_mut(a) {
                    if let Some(count) = links.get_mut(b) {
                        *count -= 1;
                        if *count == 0 {
                            links.remove(b);
                        }
                    }
                    if links.is_empty() {
                        self.pairs.remove(a);
                    }
                }
            }
        }
    }

    pub(super) fn linked(&self, a: &str, b: &str) -> bool {
        let (a, b) = if a < b { (a, b) } else { (b, a) };
        self.pairs.get(a).is_some_and(|links| links.contains_key(b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_pair_survives_until_last_source_is_evicted_or_replaced() {
        let mut index = MatchIndex::new(2);
        let party = CachedMatch {
            parties: [("a".into(), "duo".into()), ("b".into(), "duo".into())].into(),
            ..Default::default()
        };
        index.insert("1".into(), party.clone());
        index.insert("2".into(), party);
        index.insert("3".into(), CachedMatch::default());
        assert!(index.linked("b", "a"));
        index.insert("2".into(), CachedMatch::default());
        assert!(!index.linked("a", "b"));
        assert!(index.pairs.is_empty());
    }
}
