//! Result ranking — the single place the combined provider results are ordered
//! and capped. Provider match scores aren't directly comparable across sources,
//! so each is normalised to `0..1` within its own source, scaled to a common
//! base, then exact/prefix match bonuses and the personal usage bonus (frecency
//! + query affinity, see [`super::usage`]) are added on top.

use std::collections::HashMap;

use super::usage::{self, UsageStore};
use super::{ResultSource, SearchRequest, SearchResult};

/// Most results ever handed to the renderer for one query.
pub const MAX_RESULTS: usize = 20;

/// Scale of the normalised base match (points), so the bonus weights in
/// [`super::usage`] are comparable to it.
const BASE_MATCH: f64 = 1000.0;
/// Exact whole-title match — must stay decisively strong vs any personalisation.
const EXACT_BONUS: f64 = 1800.0;
/// Title starts with the query term.
const PREFIX_BONUS: f64 = 500.0;

/// Combine already-scored provider results into the final ordered list, folding
/// in cross-source normalisation, match bonuses and personal usage.
///
/// The sort is stable so equal final scores keep insertion order — the output is
/// deterministic for the same input + store (a ranking test invariant).
pub fn combine(
    results: Vec<SearchResult>,
    request: &SearchRequest,
    usage: &UsageStore,
) -> Vec<SearchResult> {
    let now = usage::now();
    let term = usage::normalize_query(&request.term);

    // Per-source best score, to normalise heterogeneous provider scales. Pinned
    // rows (i64::MAX, e.g. the calculator/indexing placeholder) are excluded so
    // they don't flatten a source to zero.
    let mut source_max: HashMap<ResultSource, i64> = HashMap::new();
    for r in &results {
        if r.score != i64::MAX {
            let m = source_max.entry(r.source).or_insert(i64::MIN);
            *m = (*m).max(r.score);
        }
    }

    let mut scored: Vec<(f64, SearchResult)> = results
        .into_iter()
        .map(|r| {
            let f = final_score(&r, &term, now, usage, &source_max);
            (f, r)
        })
        .collect();
    // Stable sort by final score descending (total_cmp handles the pinned +inf).
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    scored.truncate(MAX_RESULTS);
    scored.into_iter().map(|(_, r)| r).collect()
}

/// Final ranking score for one result: normalised base match + match bonuses +
/// usage bonus. Pinned rows (`i64::MAX`) sort first.
fn final_score(
    r: &SearchResult,
    term: &str,
    now: u64,
    usage: &UsageStore,
    source_max: &HashMap<ResultSource, i64>,
) -> f64 {
    if r.score == i64::MAX {
        return f64::INFINITY; // calculator / indexing placeholder stays first
    }
    let max = source_max.get(&r.source).copied().unwrap_or(0);
    let norm = if max > 0 {
        (r.score.max(0) as f64 / max as f64).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut f = BASE_MATCH * norm;

    if !term.is_empty() {
        let title = r.title.to_lowercase();
        if title == *term {
            f += EXACT_BONUS;
        } else if title.starts_with(term) {
            f += PREFIX_BONUS;
        }
    }

    // Personalisation only lifts results that already matched the query, so it
    // can never surface an irrelevant item.
    if let Some(id) = &r.id {
        f += usage.bonus(id, term, now);
    }
    f
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::{Action, Scope};

    const DAY: u64 = 86400;

    fn req(term: &str) -> SearchRequest {
        SearchRequest {
            mode: crate::search::Mode::Apps,
            raw: term.to_string(),
            term: term.to_string(),
            extension: None,
            scope: Scope::None,
            browse: term.is_empty(),
        }
    }

    fn app(title: &str, score: i64) -> SearchResult {
        SearchResult {
            id: Some(format!("app:{title}")),
            source: ResultSource::App,
            title: title.to_string(),
            subtitle: None,
            icon: None,
            score,
            action: Action::Launch {
                program: title.to_string(),
                args: vec![],
            },
        }
    }

    fn titles(v: &[SearchResult]) -> Vec<&str> {
        v.iter().map(|r| r.title.as_str()).collect()
    }

    #[test]
    fn exact_beats_fuzzy() {
        // A weaker raw score but an exact title match must rank first.
        let results = vec![app("Firefox ESR", 900), app("Fire", 300)];
        let out = combine(results, &req("fire"), &UsageStore::default());
        assert_eq!(titles(&out)[0], "Fire");
    }

    #[test]
    fn query_choice_gets_boosted() {
        let mut usage = UsageStore::default();
        // The user keeps picking Firefox for "fi".
        for _ in 0..5 {
            usage.record_at("app:Firefox", "fi", 1000 * DAY);
        }
        // Both match "fi"; Filelight has the stronger raw score.
        let results = vec![app("Filelight", 900), app("Firefox", 500)];
        let out = combine(results, &req("fi"), &usage);
        assert_eq!(titles(&out)[0], "Firefox", "learned choice should win");
    }

    #[test]
    fn frequent_but_irrelevant_does_not_outrank_relevant() {
        let mut usage = UsageStore::default();
        // "app:Steam" is heavily used, but for unrelated queries.
        for _ in 0..50 {
            usage.record_at("app:Steam", "steam", 1000 * DAY);
        }
        // For query "set", Settings is the prefix match; Steam only fuzzy-matches.
        let results = vec![app("Steam", 400), app("Settings", 600)];
        let out = combine(results, &req("set"), &usage);
        assert_eq!(titles(&out)[0], "Settings");
    }

    #[test]
    fn deterministic_for_same_input() {
        let results = || vec![app("Alpha", 500), app("Beta", 500), app("Gamma", 500)];
        let a = combine(results(), &req("a"), &UsageStore::default());
        let b = combine(results(), &req("a"), &UsageStore::default());
        assert_eq!(titles(&a), titles(&b));
    }

    #[test]
    fn pinned_row_stays_first() {
        let mut calc = app("= 4", i64::MAX);
        calc.source = ResultSource::Calculator;
        calc.id = None;
        let results = vec![app("anything", 999), calc];
        let out = combine(results, &req("2+2"), &UsageStore::default());
        assert_eq!(titles(&out)[0], "= 4");
    }
}
