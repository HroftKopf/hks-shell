//! Release-only manual timing. No home directory walk, Wayland session or file creation.
use super::*;
use std::hint::black_box;
use std::time::Instant;

const SCOPE: &str = "/__hks_fixture__/projects/007";

fn paths() -> impl Iterator<Item = PathBuf> {
    // Non-alphabetic traversal, mixed scripts, repeated basenames and multiple extensions.
    const STEM: &[&str] = &[
        "project",
        "Screenshot",
        "Cargo",
        "Invoice",
        "README",
        "заметки",
        "report",
        "lib",
        "client",
        "Фото",
        "icon",
        "archive",
        "main",
        "asset",
        "Март",
        "config",
    ];
    const EXT: &[&str] = &["rs", "PDF", "txt", "png", "jpg", "toml", "md"];
    (0..100_000usize).map(|i| {
        let n = (i as u64 * 73_631 % 100_000) as usize;
        let name = format!(
            "{}-{:04}.{}",
            STEM[n % STEM.len()],
            n % 4001,
            EXT[n % EXT.len()]
        );
        PathBuf::from(format!(
            "/__hks_fixture__/projects/{:03}/src/{:05}/{name}",
            i % 100,
            i / 100
        ))
    })
}

fn measure(label: &str, mut work: impl FnMut() -> Vec<SearchResult>) {
    let reference = work();
    let mut times = Vec::new();
    for _ in 0..51 {
        let start = Instant::now();
        let rows = black_box(work());
        times.push(start.elapsed());
        assert_eq!(rows.len(), reference.len());
    }
    times.sort_unstable();
    println!(
        "{label:20} rows={:2} median={:>8.3} ms  p95={:>8.3} ms",
        reference.len(),
        times[25].as_secs_f64() * 1000.0,
        times[48].as_secs_f64() * 1000.0
    );
}

#[test]
#[ignore = "manual release timing, 100k synthetic paths"]
fn file_index_latency() {
    let (provider, bytes) = fixture();
    println!(
        "file payload + entry storage (excluding directories): {:.2} MiB",
        bytes as f64 / 1048576.0
    );
    measure("browse", || provider.all());
    for term in [
        "a",
        "prj",
        "зам",
        ".pdf",
        "no-result-xyz",
        "in:/__hks_fixture__/projects/007 re",
    ] {
        let request = SearchRequest::build(Mode::Files, term);
        measure(term, || provider.search(&request));
    }
}

fn fixture() -> (FileProvider, usize) {
    let entries = paths().map(FileEntry::new).collect();
    let index = Index::new(entries, HashSet::from([directory(Path::new(SCOPE))]));
    let (payload, storage) = index.entry_bytes();
    (
        FileProvider {
            index: Arc::new(OnceLock::from(index)),
            scope_cache: Mutex::default(),
        },
        payload + storage,
    )
}
