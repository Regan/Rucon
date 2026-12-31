//! Benchmark the production cache directly without exposing it as a library API.
#[path = "../src/cache.rs"]
mod cache;
use cache::Lru;
use std::{hint::black_box, time::Instant};

fn main() {
    let mut store = Lru::new(500);
    for id in 0..500 {
        store.insert(id, id);
    }
    let mut hits = Vec::new();
    let mut misses = Vec::new();
    for pass in 0..5 {
        let base = pass * 10_000;
        let start = Instant::now();
        for i in 0..100_000 {
            black_box(store.get(&black_box(base + (i % 500))).unwrap());
        }
        hits.push(start.elapsed() / 100_000);
        let start = Instant::now();
        for id in base + 500..base + 10_500 {
            black_box(store.insert(id, id));
        }
        misses.push(start.elapsed() / 10_000);
    }
    hits.sort_unstable();
    misses.sort_unstable();
    println!("500-entry cache hit  {:?} median", hits[2]);
    println!("Insert with eviction  {:?} median", misses[2]);
    assert_eq!(store.iter_oldest_first().len(), 500);
    assert!(store.get_mut(&50_000).is_some());
    store.remove(&50_000);
    assert!(store.get(&50_000).is_none());
}
