//! Synthetic in-memory history. Never reads or changes the desktop clipboard.
use super::*;
use std::hint::black_box;
use std::time::{Duration, Instant};

fn anon_kib() -> Option<i64> {
    let smaps = std::fs::read_to_string("/proc/self/smaps_rollup").ok()?;
    let line = smaps.lines().find(|line| line.starts_with("Pss_Anon:"))?;
    line.split_whitespace().nth(1)?.parse().ok()
}

#[test]
#[ignore = "manual release timing, 50 synthetic 256 KiB logs"]
fn clipboard_history_latency() {
    const SIZE: usize = 256 * 1024;
    const LOG: &str = "2026-12-01T22:36:08 INFO setup stage [200 OK] GET /api/resource/12?id=1034 assets/frame-1.42.png returned 117 kB\n";
    const TAIL: &str = "END: Filter_-42   ";
    let history: Vec<Clip> = (0..50)
        .map(|i| {
            let mut text = format!("Process {i:02} INFO пример лог ");
            while text.len() + LOG.len() < SIZE - TAIL.len() {
                text.push_str(LOG);
            }
            text.push_str(&" ".repeat(SIZE - TAIL.len() - text.len()));
            text.push_str(TAIL);
            clip(text)
        })
        .collect();

    // Both snapshots can coexist while the launcher replaces the old list.
    let before = anon_kib();
    let old = results(&history, "/all");
    let new = results(&history, "iNFO");
    if let (Some(a), Some(b)) = (before, anon_kib()) {
        println!("Anonymous PSS delta for two result lists: {} KiB", b - a);
    }
    assert_eq!((old.len(), new.len()), (50, 50));
    drop(black_box((old, new)));

    for (label, query) in [
        ("browse", "/all"),
        ("early", "info"),
        ("late", "filter_-42"),
        ("absent", "nomatch"),
    ] {
        black_box(results(&history, query));
        let mut times = [Duration::ZERO; 15];
        for elapsed in &mut times {
            let start = Instant::now();
            let rows = results(black_box(&history), black_box(query));
            *elapsed = start.elapsed();
            black_box(rows);
        }
        times.sort_unstable();
        println!("{label} median {:.3} ms", times[7].as_secs_f64() * 1000.);
    }
}

#[test]
#[ignore = "manual release timing, 50 synthetic 1 MiB Cyrillic entries"]
fn clipboard_cyrillic_latency() {
    let before = anon_kib();
    let history: Vec<Clip> = (0..50).map(|_| clip("Ж".repeat(512 * 1024))).collect();
    let original_bytes: usize = history.iter().map(|entry| entry.text.capacity()).sum();
    let cache_bytes: usize = history.iter().map(|entry| entry.search.heap_bytes()).sum();
    println!(
        "Clipboard original {:.2} MiB, search index/cache {:.2} MiB",
        original_bytes as f64 / 1048576.0,
        cache_bytes as f64 / 1048576.0
    );
    if let (Some(a), Some(b)) = (before, anon_kib()) {
        println!("Anonymous PSS delta for history: {} KiB", b - a);
    }
    let mut times = [Duration::ZERO; 15];
    for elapsed in &mut times {
        let start = Instant::now();
        let rows = results(black_box(&history), black_box("нет совпадения"));
        *elapsed = start.elapsed();
        assert_eq!(rows[0].title, "No matches");
        black_box(rows);
    }
    times.sort_unstable();
    println!(
        "Cyrillic absent median {:.3} ms",
        times[7].as_secs_f64() * 1000.
    );
}

// Exercise non-repetitive mixed-case queries as well as a cheap absent match.
#[test]
#[ignore = "manual release timing, large mixed Unicode entries"]
fn clipboard_indexed_latency() {
    let history: Vec<Clip> = (0..50)
        .map(|i| {
            clip(format!(
                "{}{} tail-ЁЖ-{i:02}",
                "ПрИвЕт abcXbcd ERROR 1234\n".repeat(20_000),
                "Ж".repeat(100_000)
            ))
        })
        .collect();
    for (label, query, expected) in [
        ("early", "привет", 50),
        ("late", "tail-ёж-49", 1),
        ("gram collision", "abcd", 0),
        ("absent", "нет совпадения", 0),
    ] {
        let mut times = [Duration::ZERO; 15];
        for elapsed in &mut times {
            let start = Instant::now();
            let rows = results(black_box(&history), black_box(query));
            *elapsed = start.elapsed();
            assert_eq!(
                rows.iter().filter(|row| row.is_selectable()).count(),
                expected
            );
            black_box(rows);
        }
        times.sort_unstable();
        println!(
            "Indexed {label} median {:.3} ms",
            times[7].as_secs_f64() * 1000.
        );
    }
}
