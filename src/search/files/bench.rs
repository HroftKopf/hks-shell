//! Release-only manual timing. Uses synthetic paths or a private on-disk fixture.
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
        for (row, expected) in rows.iter().zip(&reference) {
            assert_eq!(row.id, expected.id);
            assert_eq!(row.score, expected.score);
        }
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
    let entries = paths().collect();
    let index = Index::new(entries, HashSet::from([directory(Path::new(SCOPE))]));
    let (payload, storage) = index.entry_bytes();
    (
        FileProvider {
            index,
            scope_cache: Mutex::default(),
        },
        payload + storage,
    )
}

/// Exercise the production mailbox and real metadata reads. The worker takes
/// its index root from HOME. Only a separate test process sees the fixture.
#[test]
#[ignore = "manual release timing, creates 100k files in a temporary directory"]
fn file_worker_latency() {
    use crate::search::background::Worker;
    use std::{env, fs, process};
    const FIXTURE: &str = "HKS_TEST_FILE_WORKER";
    if env::var_os(FIXTURE).is_none() {
        let home = env::temp_dir().join(format!("hks-worker-{}", process::id()));
        fs::create_dir(&home).unwrap();
        let run = || -> std::io::Result<process::ExitStatus> {
            for i in 0..1000 {
                let folder = home.join(format!("project-{i:04}"));
                fs::create_dir(&folder)?;
                for j in 0..100 {
                    fs::File::create(folder.join(format!("report-{i:04}-{j:02}.pdf")))?;
                }
            }
            process::Command::new(env::current_exe()?)
                .args([
                    "--ignored",
                    "--exact",
                    "search::files::bench::file_worker_latency",
                    "--nocapture",
                ])
                .env(FIXTURE, &home)
                .env("HOME", &home)
                .status()
        };
        let status = run();
        fs::remove_dir_all(&home).unwrap();
        assert!(status.unwrap().success());
        return;
    }
    assert_eq!(env::var_os("HOME"), env::var_os(FIXTURE));
    let start = Instant::now();
    let worker = Worker::spawn();
    let wait = || {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(reply) = worker.take() {
                return reply.rows;
            }
            assert!(Instant::now() < deadline, "file worker did not answer");
            std::thread::sleep(Duration::from_micros(50));
        }
    };
    for _ in 0..4000 {
        assert!(worker.submit(Mode::Files, "obsolete"));
    }
    assert!(worker.submit(Mode::Files, "report-0999-99"));
    let submitted = start.elapsed();
    let rows = wait();
    let indexed = start.elapsed();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "report-0999-99.pdf");
    println!("4001 requests including worker startup {submitted:?}, latest reply {indexed:?}");
    measure("worker common", || {
        assert!(worker.submit(Mode::Files, "report"));
        wait()
    });
    measure("worker specific", || {
        assert!(worker.submit(Mode::Files, "report-0001-01"));
        wait()
    });
}
