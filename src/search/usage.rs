//! Personal usage store: records which result the user activates for which
//! query, and turns that into a frecency + query-affinity bonus fed back into
//! ranking (see [`super::ranking`]) so the launcher gradually learns the user's
//! choices. Persisted atomically (temp file, fsync, rename) under the XDG state
//! dir; a corrupt or missing store degrades to empty and never panics.
//!
//! On-disk format is a versioned, tolerant line list (unknown/short lines are
//! skipped). A leading `v` version header guards it, and the `<id>`/`<query>`
//! fields are backslash-escaped so a tab or newline in a filename can't break
//! the record structure:
//! ```text
//! r\t<id>\t<count>\t<last_unix_secs>
//! q\t<id>\t<normalized-query>\t<count>\t<last_unix_secs>
//! ```

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// On-disk format version. Bump when the line grammar changes incompatibly;
/// [`UsageStore::parse`] discards a store written by any other version, and a
/// header-less file is read as the pre-versioning legacy format.
const FORMAT_VERSION: u32 = 1;

/// Distinct query associations kept per result (least useful evicted).
const MAX_QUERIES_PER_RESULT: usize = 12;
/// Global cap on tracked results (least-recently-used evicted beyond this).
const MAX_TRACKED: usize = 2000;
/// Longest query string associated with a result (longer is truncated).
const MAX_QUERY_LEN: usize = 32;
/// Results untouched for this many days are pruned on save.
const STALE_DAYS: u64 = 120;

/// Recency e-folding time in days (a bonus decays by 1/e every this many days).
const HALFLIFE_DAYS: f64 = 14.0;

// Bonus weights (points; ranking's normalised base match spans ~0..BASE_MATCH).
const FREQ_WEIGHT: f64 = 60.0;
const RECENCY_WEIGHT: f64 = 120.0;
const QUERY_WEIGHT: f64 = 300.0;
const QUERY_RECENCY_WEIGHT: f64 = 150.0;

struct QueryUsage {
    count: u32,
    last: u64,
}

struct ResultUsage {
    count: u64,
    last: u64,
    queries: HashMap<String, QueryUsage>,
}

/// In-memory usage statistics, loaded once and updated on each activation.
#[derive(Default)]
pub struct UsageStore {
    results: HashMap<String, ResultUsage>,
    /// Set when in-memory stats have changed but not yet been persisted; the
    /// event loop calls [`flush`](Self::flush) off the activation hot path.
    dirty: bool,
}

impl UsageStore {
    /// Load the store from disk; missing or corrupt → empty (logged, not fatal).
    pub fn load() -> Self {
        let Some(path) = store_path() else {
            return UsageStore::default();
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return UsageStore::default();
        };
        UsageStore::parse(&text)
    }

    /// Parse the on-disk text into a store. Tolerant: unknown/short lines are
    /// skipped; a recognised-but-different [`FORMAT_VERSION`] yields an empty
    /// store (we can't read it) rather than mis-parsing; a missing version
    /// header is treated as the legacy pre-versioning format.
    fn parse(text: &str) -> Self {
        let mut store = UsageStore::default();
        let mut lines = text.lines().peekable();
        if let Some(first) = lines.peek() {
            let mut vf = first.split('\t');
            if vf.next() == Some("v") {
                let version: u32 = vf.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                if version != FORMAT_VERSION {
                    return store; // format we don't understand → start empty
                }
                lines.next(); // consume the header
            }
        }
        for line in lines {
            let mut f = line.split('\t');
            match f.next() {
                Some("r") => {
                    if let (Some(id), Some(count), Some(last)) = (f.next(), f.next(), f.next()) {
                        let entry = store.entry(unescape_field(id));
                        entry.count = count.parse().unwrap_or(0);
                        entry.last = last.parse().unwrap_or(0);
                    }
                }
                Some("q") => {
                    if let (Some(id), Some(query), Some(count), Some(last)) =
                        (f.next(), f.next(), f.next(), f.next())
                    {
                        let entry = store.entry(unescape_field(id));
                        entry.queries.insert(
                            unescape_field(query),
                            QueryUsage {
                                count: count.parse().unwrap_or(0),
                                last: last.parse().unwrap_or(0),
                            },
                        );
                    }
                }
                _ => {}
            }
        }
        store
    }

    /// Get or insert the result entry for `id` (shared by the `r`/`q` line parsers).
    fn entry(&mut self, id: String) -> &mut ResultUsage {
        self.results.entry(id).or_insert(ResultUsage {
            count: 0,
            last: 0,
            queries: HashMap::new(),
        })
    }

    /// Record an activation of `id` for `query` (raw; normalised here). Only the
    /// in-memory stats are touched and a dirty flag is set — persistence happens
    /// later via [`flush`](Self::flush), so pressing Enter never blocks on disk
    /// I/O before the chosen app launches. No-op for an empty id.
    pub fn record(&mut self, id: &str, query: &str) {
        if id.is_empty() {
            return;
        }
        self.record_at(id, query, now());
        self.dirty = true;
    }

    /// Persist pending changes if any (temp file + rename). Called from the idle
    /// event-loop tick, off the activation hot path.
    pub fn flush(&mut self) {
        if self.dirty {
            self.save();
            self.dirty = false;
        }
    }

    /// Update the in-memory stats without persisting (timestamp injectable for
    /// tests).
    pub(crate) fn record_at(&mut self, id: &str, query: &str, now: u64) {
        let entry = self.results.entry(id.to_string()).or_insert(ResultUsage {
            count: 0,
            last: 0,
            queries: HashMap::new(),
        });
        entry.count += 1;
        entry.last = now;

        let q = normalize_query(query);
        if !q.is_empty() {
            let qu = entry
                .queries
                .entry(q)
                .or_insert(QueryUsage { count: 0, last: 0 });
            qu.count += 1;
            qu.last = now;
            // Keep only the most useful query associations (by count, then age).
            if entry.queries.len() > MAX_QUERIES_PER_RESULT {
                let mut kept: Vec<(String, u32, u64)> = entry
                    .queries
                    .iter()
                    .map(|(k, v)| (k.clone(), v.count, v.last))
                    .collect();
                kept.sort_by(|a, b| b.1.cmp(&a.1).then(b.2.cmp(&a.2)));
                kept.truncate(MAX_QUERIES_PER_RESULT);
                let keep: std::collections::HashSet<String> =
                    kept.into_iter().map(|(k, _, _)| k).collect();
                entry.queries.retain(|k, _| keep.contains(k));
            }
        }

        // Global cap: drop the least-recently-used results.
        if self.results.len() > MAX_TRACKED {
            let mut by_last: Vec<(String, u64)> = self
                .results
                .iter()
                .map(|(k, v)| (k.clone(), v.last))
                .collect();
            by_last.sort_by_key(|&(_, last)| std::cmp::Reverse(last));
            by_last.truncate(MAX_TRACKED);
            let keep: std::collections::HashSet<String> =
                by_last.into_iter().map(|(k, _)| k).collect();
            self.results.retain(|k, _| keep.contains(k));
        }
    }

    /// Personalisation bonus for `id` under the (already normalised) `query`:
    /// global frequency + recency, plus a query-affinity term when this exact
    /// query has picked this result before. `0` for an untracked id.
    pub(crate) fn bonus(&self, id: &str, query: &str, now: u64) -> f64 {
        let Some(r) = self.results.get(id) else {
            return 0.0;
        };
        // Frequency is logarithmic so a heavily-used item lifts but never
        // dominates; recency decays with age.
        let mut b = FREQ_WEIGHT * (1.0 + r.count as f64).ln()
            + RECENCY_WEIGHT * decay(now.saturating_sub(r.last));
        if !query.is_empty()
            && let Some(q) = r.queries.get(query)
        {
            b += QUERY_WEIGHT * (1.0 + q.count as f64).ln()
                + QUERY_RECENCY_WEIGHT * decay(now.saturating_sub(q.last));
        }
        b
    }

    /// Serialise + write atomically (temp file, fsync, rename). Best-effort: a
    /// write failure is ignored (usage is not critical state) but never leaves a
    /// torn store — a crash sees either the old file or the fully-written new one.
    fn save(&self) {
        let Some(path) = store_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let out = self.serialize_at(now());
        let tmp = path.with_extension("tmp");
        let written = std::fs::File::create(&tmp).and_then(|mut f| {
            f.write_all(out.as_bytes())?;
            f.sync_all() // flush to disk before the rename makes it visible
        });
        if written.is_ok() {
            let _ = std::fs::rename(&tmp, &path);
            // Persist the rename itself so a crash can't lose it either.
            if let Some(parent) = path.parent()
                && let Ok(dir) = std::fs::File::open(parent)
            {
                let _ = dir.sync_all();
            }
        } else {
            let _ = std::fs::remove_file(&tmp); // don't leave a partial temp behind
        }
    }

    /// Serialise the (stale-pruned) store to the on-disk text format. `now` sets
    /// the staleness cutoff; split out so it can be tested without touching disk.
    fn serialize_at(&self, now: u64) -> String {
        let cutoff = now.saturating_sub(STALE_DAYS * 86400);
        let mut out = format!("v\t{FORMAT_VERSION}\n");
        for (id, r) in &self.results {
            if r.last < cutoff {
                continue; // prune stale
            }
            let id = escape_field(id);
            out.push_str(&format!("r\t{id}\t{}\t{}\n", r.count, r.last));
            for (q, qu) in &r.queries {
                let q = escape_field(q);
                out.push_str(&format!("q\t{id}\t{q}\t{}\t{}\n", qu.count, qu.last));
            }
        }
        out
    }
}

/// Escape a field so it can never contain the record delimiters (`\t`, `\n`):
/// backslash, tab and newline become `\\`, `\t`, `\n`. Inverse of
/// [`unescape_field`].
fn escape_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            _ => out.push(c),
        }
    }
    out
}

/// Reverse of [`escape_field`]. Tolerant of a stray trailing/unknown backslash
/// (kept verbatim) so a hand-edited store never loses data.
fn unescape_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('\\') => out.push('\\'),
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Current unix time in whole seconds (0 if the clock is before the epoch).
pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Normalise a query for stable association: lowercase, collapse whitespace,
/// truncate to [`MAX_QUERY_LEN`] chars.
pub(crate) fn normalize_query(q: &str) -> String {
    let joined = q.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = joined.to_lowercase();
    if lower.chars().count() > MAX_QUERY_LEN {
        lower.chars().take(MAX_QUERY_LEN).collect()
    } else {
        lower
    }
}

/// Exponential recency decay: `1.0` at age 0, falling by `1/e` every
/// [`HALFLIFE_DAYS`] days.
fn decay(age_secs: u64) -> f64 {
    let days = age_secs as f64 / 86400.0;
    (-days / HALFLIFE_DAYS).exp()
}

/// `$XDG_STATE_HOME/hks-shell/usage` (fallback `~/.local/state/hks-shell/usage`).
fn store_path() -> Option<PathBuf> {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .map(|d| d.join("hks-shell").join("usage"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 86400;

    #[test]
    fn normalize_collapses_and_lowercases() {
        assert_eq!(normalize_query("  FooBar  Baz "), "foobar baz");
        let long = "a".repeat(50);
        assert_eq!(normalize_query(&long).chars().count(), MAX_QUERY_LEN);
    }

    #[test]
    fn query_affinity_beats_bare_frequency() {
        let now = 1_000 * DAY;
        let mut s = UsageStore::default();
        // "app:b" used more overall, but "app:a" is the one picked for "fi".
        for _ in 0..10 {
            s.record_at("app:b", "other", now);
        }
        s.record_at("app:a", "fi", now);
        let fi = normalize_query("fi");
        assert!(
            s.bonus("app:a", &fi, now) > s.bonus("app:b", &fi, now),
            "query-specific pick should win its own query"
        );
    }

    #[test]
    fn recency_decays_over_time() {
        let now = 1_000 * DAY;
        let mut s = UsageStore::default();
        s.record_at("app:a", "x", now - 60 * DAY); // old
        s.record_at("app:b", "x", now); // fresh
        let q = normalize_query("x");
        assert!(s.bonus("app:b", &q, now) > s.bonus("app:a", &q, now));
        // The same fresh entry is worth less once it ages.
        let fresh = s.bonus("app:b", &q, now);
        let aged = s.bonus("app:b", &q, now + 30 * DAY);
        assert!(aged < fresh);
    }

    #[test]
    fn untracked_id_has_no_bonus() {
        let s = UsageStore::default();
        assert_eq!(s.bonus("app:none", "fi", 0), 0.0);
    }

    #[test]
    fn escape_round_trips_delimiters_and_backslash() {
        for s in [
            "plain",
            "with\ttab",
            "line\nbreak",
            "back\\slash",
            "\\",
            "a\\tb",
        ] {
            assert_eq!(unescape_field(&escape_field(s)), s);
        }
    }

    #[test]
    fn persistence_round_trips_ids_with_control_chars() {
        let now = 1_000 * DAY;
        let mut s = UsageStore::default();
        // A real filename can contain tabs, newlines and backslashes; the id and
        // a backslash-bearing query must survive serialise → parse intact.
        let id = "file:/home/u/we\tir\nd\\name";
        s.record_at(id, "back\\slash", now);

        let back = UsageStore::parse(&s.serialize_at(now));

        assert!(
            back.results.contains_key(id),
            "id round-trips through escaping"
        );
        let q = normalize_query("back\\slash");
        assert!(
            back.results[id].queries.contains_key(&q),
            "escaped query round-trips"
        );
    }

    #[test]
    fn unknown_version_loads_empty() {
        let text = format!("v\t{}\nr\tapp:x\t3\t100\n", FORMAT_VERSION + 1);
        assert!(
            UsageStore::parse(&text).results.is_empty(),
            "a future format version is discarded, not mis-parsed"
        );
    }

    #[test]
    fn legacy_headerless_file_still_loads() {
        // Files written before versioning have no `v` header.
        let s = UsageStore::parse("r\tapp:x\t3\t100\n");
        assert_eq!(s.results["app:x"].count, 3);
    }

    #[test]
    fn query_associations_are_capped() {
        let now = 1_000 * DAY;
        let mut s = UsageStore::default();
        for i in 0..(MAX_QUERIES_PER_RESULT + 5) {
            s.record_at("app:a", &format!("q{i}"), now);
        }
        assert!(s.results["app:a"].queries.len() <= MAX_QUERIES_PER_RESULT);
    }
}
