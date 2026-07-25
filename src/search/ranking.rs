//! Result ranking — the single place the combined provider results are ordered
//! and capped. Stage 1 keeps the historical behaviour (score-descending, stable,
//! truncated); later stages fold in usage/frecency bonuses and cross-provider
//! score normalisation here so no provider has to know about the others.

use super::{SearchRequest, SearchResult};

/// Most results ever handed to the renderer for one query.
pub const MAX_RESULTS: usize = 20;

/// Combine already-scored provider results into the final ordered list.
///
/// Sorting is stable so equal scores keep provider order, which makes the output
/// deterministic for the same input (a ranking test invariant).
pub fn combine(mut results: Vec<SearchResult>, _request: &SearchRequest) -> Vec<SearchResult> {
    results.sort_by(|a, b| b.score.cmp(&a.score));
    results.truncate(MAX_RESULTS);
    results
}
