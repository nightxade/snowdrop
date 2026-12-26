//! Timings over a large made-up history. Run by hand:
//! `cargo test -p snowdrop-history --release --test measure -- --ignored --nocapture`.
#![allow(clippy::unwrap_used, reason = "made-up data in tests")]

mod common;

use std::time::Instant;

use common::*;
use snowdrop_history::{From, Scan, Search};

#[test]
#[ignore = "a measurement, not a check"]
fn a_hundred_thousand_messages() {
    let disk = OnDisk::new();
    let mut h = disk.open();
    let batches: Vec<Vec<_>> = (0..200)
        .map(|batch| {
            (0..500)
                .map(|i| {
                    let n = batch * 500 + i;
                    let body = format!("made-up message {n} about nothing in particular");
                    text(&format!("group:c{}", n % 50), "+15550123", n, &body)
                })
                .collect()
        })
        .collect();
    let started = Instant::now();
    for batch in batches {
        add(&mut h, batch);
    }
    println!("insert: {:?}", started.elapsed());
    drop(h);
    let size = std::fs::metadata(disk.path()).unwrap().len();
    println!("file: {} MB", size / 1_000_000);

    let started = Instant::now();
    let mut h = disk.open();
    println!("open: {:?}", started.elapsed());
    let started = Instant::now();
    let page = h.page(&chat("group:c7"), From::Newest, 50).unwrap();
    println!("page of {}: {:?}", page.len(), started.elapsed());
    let started = Instant::now();
    let search = Search {
        limit: 50,
        ..Search::default()
    };
    let found = h
        .search("absentword", search, &mut Scan::default())
        .unwrap();
    println!("search, {} found: {:?}", found.len(), started.elapsed());
}
