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

    // Resolve live presence party IDs once (`O(n)` instead of `O(n^2)` map lookups).
    let mut live_ids: Vec<Option<&str>> = puuids
        .iter()
        .map(|id| {
            presence_parties
                .get(*id)
                .map(String::as_str)
                .filter(|p| !p.is_empty())
        })
        .collect();

    // Live presence partyId (friends in the match).
    for i in 0..n {
        let Some(a) = live_ids[i] else { continue };
        for j in (i + 1)..n {
            if in_local_party[i] == in_local_party[j] && live_ids[j] == Some(a) {
                dsu.union(i, j);
            }
        }
    }

    // History can fill gaps, but must never connect two different live parties,
    // even through a third player whose presence is missing.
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

    let mut roots = vec![0usize; n];
    let mut comp_size = vec![0usize; n];
    let mut comp_has_local = vec![false; n];
    let mut comp_first = vec![usize::MAX; n];
    for i in 0..n {
        let root = dsu.find(i);
        roots[i] = root;
        comp_size[root] += 1;
        if puuids[i] == local_puuid {
            comp_has_local[root] = true;
            comp_first[root] = i;
        } else if !comp_has_local[root] && i < comp_first[root] {
            comp_first[root] = i;
        }
    }

    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&i| {
        let root = roots[i];
        (
            !comp_has_local[root],
            comp_size[root] < 2,
            Reverse(comp_size[root]),
            comp_first[root],
            puuids[i] != local_puuid,
            i,
        )
    });

    let mut groups = vec![None; n];
    let mut prev_root = usize::MAX;
    let mut current_id = None;
    for &idx in &order {
        let root = roots[idx];
        if comp_size[root] < 2 {
            prev_root = root;
            current_id = None;
            continue;
        }
        if root != prev_root {
            let id = *next_group;
            *next_group = next_group.wrapping_add(1);
            current_id = Some(id);
            prev_root = root;
        }
        groups[idx] = current_id;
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

    #[test]
    fn handles_empty_roster_out_of_bounds_history_and_stack_sizes() {
        let empty = HashSet::new();
        let live = HashMap::new();
        let mut next = 0;
        assert_eq!(
            assign_parties(&[], "me", &empty, &live, &[(0, 1)], &mut next),
            (vec![], vec![])
        );
        assert_eq!(next, 0);

        // Authoritative solo local player resists stale history and presence.
        let solo_local: HashSet<String> = ["me".into()].into();
        let stale_presence: HashMap<String, String> =
            [("me".into(), "p".into()), ("other".into(), "p".into())].into();
        let (_, g) = assign_parties(
            &["me", "other"],
            "me",
            &solo_local,
            &stale_presence,
            &[(0, 1), (9, 10)],
            &mut next,
        );
        assert_eq!(g, [None, None]);

        // Larger stack precedes smaller stack.
        let (order, groups) = assign_parties(
            &["d1", "d2", "t1", "t2", "t3"],
            "other",
            &empty,
            &live,
            &[(0, 1), (2, 3), (3, 4)],
            &mut next,
        );
        assert_eq!(order, [2, 3, 4, 0, 1]);
        assert_eq!(
            order.iter().map(|&i| groups[i]).collect::<Vec<_>>(),
            [Some(0), Some(0), Some(0), Some(1), Some(1)]
        );
    }
}
