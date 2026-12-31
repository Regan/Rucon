//! Small bounded caches. Hits update one counter, eviction only scans on a full insertion.
use std::{borrow::Borrow, collections::HashMap, hash::Hash};

pub(crate) struct Lru<K, V> {
    entries: HashMap<K, (u64, V)>,
    limit: usize,
    tick: u64,
}

impl<K: Eq + Hash + Clone, V> Lru<K, V> {
    pub(crate) fn new(limit: usize) -> Self {
        assert!(limit > 0);
        Self {
            entries: HashMap::new(),
            limit,
            tick: 0,
        }
    }

    pub(crate) fn get<Q: ?Sized + Eq + Hash>(&mut self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        let (stamp, value) = self.entries.get_mut(key)?;
        self.tick += 1;
        *stamp = self.tick;
        Some(value)
    }

    pub(crate) fn remove<Q: ?Sized + Eq + Hash>(&mut self, key: &Q)
    where
        K: Borrow<Q>,
    {
        self.entries.remove(key);
    }

    pub(crate) fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        let (stamp, value) = self.entries.get_mut(key)?;
        self.tick += 1;
        *stamp = self.tick;
        Some(value)
    }

    /// Return a replaced or evicted item so secondary indexes can remove it.
    pub(crate) fn insert(&mut self, key: K, value: V) -> Option<(K, V)> {
        self.tick += 1;
        if let Some((old_key, (_, old))) = self.entries.remove_entry(&key) {
            self.entries.insert(key, (self.tick, value));
            return Some((old_key, old));
        }
        let evicted = if self.entries.len() == self.limit {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, (stamp, _))| *stamp)
                .map(|(k, _)| k.clone())?;
            self.entries.remove_entry(&oldest).map(|(k, (_, v))| (k, v))
        } else {
            None
        };
        self.entries.insert(key, (self.tick, value));
        evicted
    }

    pub(crate) fn iter_oldest_first(&self) -> Vec<(&K, &V)> {
        let mut items: Vec<_> = self
            .entries
            .iter()
            .map(|(k, (stamp, v))| (*stamp, k, v))
            .collect();
        items.sort_by_key(|(stamp, _, _)| *stamp);
        items.into_iter().map(|(_, k, v)| (k, v)).collect()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn at_capacity_evicts_only_least_recently_used() {
        let mut cache = super::Lru::new(500);
        for i in 0..500 {
            assert!(cache.insert(i, i).is_none());
        }
        assert_eq!(cache.get(&0), Some(&0));
        assert_eq!(cache.insert(500, 500), Some((1, 1)));
        assert_eq!(cache.insert(3, 42), Some((3, 3)));
        assert_eq!(cache.get(&3), Some(&42));
        assert_eq!(cache.get(&0), Some(&0));
        assert_eq!(cache.iter_oldest_first().len(), 500);
    }
}
