use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    hash::BuildHasher,
};

struct DisjointSet {
    parent: Vec<usize>,
}

impl DisjointSet {
    fn new(len: usize) -> Self {
        Self {
            parent: (0..len).collect(),
        }
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra != rb {
            if ra < rb {
                self.parent[rb] = ra;
            } else {
                self.parent[ra] = rb;
            }
        }
    }
}

/// Groups players on a single team who are queued together, assigning shared
/// group IDs for parties of 2+ and returning a display order that keeps each
/// party adjacent (with the local player's group first).
pub fn assign_parties<S1: BuildHasher, S2: BuildHasher>(
    puuids: &[&str],
    local_puuid: &str,
    local_party: &HashSet<String, S1>,
    presence_parties: &HashMap<String, String, S2>,
    history_pairs: &[(usize, usize)],
    next_group: &mut u8,
) -> (Vec<usize>, Vec<Option<u8>>) {
    let n = puuids.len();
    let mut dsu = DisjointSet::new(n);

    // Authoritative membership from /parties/v1/parties prevents stale history false merges.
    let local_auth = local_party.contains(local_puuid);
    let in_local_party: Vec<bool> = puuids
        .iter()
        .map(|id| local_auth && local_party.contains(*id))
        .collect();
    if let Some(first) = in_local_party.iter().position(|&b| b) {
        for (i, &member) in in_local_party.iter().enumerate().skip(first + 1) {
            if member {
                dsu.union(first, i);
            }
        }
    }

    // Live presence partyId (friends in the match).
    for i in 0..n {
        for j in (i + 1)..n {
            if in_local_party[i] != in_local_party[j] {
                continue;
            }
            if let (Some(a), Some(b)) = (
                presence_parties.get(puuids[i]),
                presence_parties.get(puuids[j]),
            ) && !a.is_empty()
                && a == b
            {
                dsu.union(i, j);
            }
        }
    }

    // History can fill gaps, but must never connect two different live parties,
    // even through a third player whose presence is missing.
    let mut live_ids: Vec<_> = puuids
        .iter()
        .map(|id| presence_parties.get(*id).filter(|p| !p.is_empty()))
        .collect();
    for &(i, j) in history_pairs {
        if i >= n || j >= n || in_local_party[i] || in_local_party[j] {
            continue;
        }
        let (a, b) = (dsu.find(i), dsu.find(j));
        if matches!((live_ids[a], live_ids[b]), (Some(x), Some(y)) if x != y) {
            continue;
        }
        let known = live_ids[a].or(live_ids[b]);
        dsu.union(a, b);
        live_ids[dsu.find(a)] = known;
    }

    let mut root_to_comp = vec![usize::MAX; n];
    let mut components: Vec<Vec<usize>> = Vec::with_capacity(n);
    for i in 0..n {
        let root = dsu.find(i);
        let slot = root_to_comp[root];
        if slot == usize::MAX {
            root_to_comp[root] = components.len();
            components.push(vec![i]);
        } else {
            components[slot].push(i);
        }
    }
    for comp in &mut components {
        comp.sort_by_key(|&i| (puuids[i] != local_puuid, i));
    }
    components.sort_by_key(|comp| {
        let has_local = comp.iter().any(|&i| puuids[i] == local_puuid);
        let is_party = comp.len() >= 2;
        (!has_local, !is_party, Reverse(comp.len()), comp[0])
    });

    let mut groups = vec![None; n];
    let mut order = Vec::with_capacity(n);
    for comp in components {
        let id = if comp.len() >= 2 {
            let id = *next_group;
            *next_group = next_group.wrapping_add(1);
            Some(id)
        } else {
            None
        };
        for idx in comp {
            groups[idx] = id;
            order.push(idx);
        }
    }
    (order, groups)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_stacks_and_respects_authoritative_local_party() {
        let puuids = ["solo1", "friend", "duo_a", "me", "duo_b"];
        let local_party: HashSet<String> = ["me".into(), "friend".into()].into();
        let presence = HashMap::new();
        let history = [(1, 0), (2, 4)];
        let mut next = 0;

        let (order, groups) =
            assign_parties(&puuids, "me", &local_party, &presence, &history, &mut next);
        let ordered_puuids: Vec<_> = order.iter().map(|&i| puuids[i]).collect();
        let ordered_groups: Vec<_> = order.iter().map(|&i| groups[i]).collect();

        assert_eq!(ordered_puuids, ["me", "friend", "duo_a", "duo_b", "solo1"]);
        assert_eq!(ordered_groups, [Some(0), Some(0), Some(1), Some(1), None]);
        assert_eq!(next, 2);
    }

    #[test]
    fn live_presence_links_opponents_and_leaves_solos_ungrouped() {
        let puuids = ["e0", "e1", "e2", "e3", "e4"];
        let local_party = HashSet::new();
        let presence: HashMap<String, String> = [
            ("e1".into(), "party-x".into()),
            ("e4".into(), "party-x".into()),
        ]
        .into();
        let mut next = 2;

        let (order, groups) =
            assign_parties(&puuids, "me", &local_party, &presence, &[], &mut next);
        let ordered_puuids: Vec<_> = order.iter().map(|&i| puuids[i]).collect();
        let ordered_groups: Vec<_> = order.iter().map(|&i| groups[i]).collect();

        assert_eq!(ordered_puuids, ["e1", "e4", "e0", "e2", "e3"]);
        assert_eq!(ordered_groups, [Some(2), Some(2), None, None, None]);
    }
    #[test]
    fn distinct_live_parties_cannot_be_merged_by_history_or_an_unknown_player() {
        let live: HashMap<String, String> =
            [("a".into(), "red".into()), ("b".into(), "blue".into())].into();
        for pairs in [vec![(0, 1)], vec![(2, 0), (1, 2)], vec![(1, 2), (0, 2)]] {
            let (_, g) = assign_parties(
                &["a", "b", "c"],
                "me",
                &HashSet::new(),
                &live,
                &pairs,
                &mut 0,
            );
            assert!(g[0].is_none() || g[0] != g[1]);
        }
    }
}
