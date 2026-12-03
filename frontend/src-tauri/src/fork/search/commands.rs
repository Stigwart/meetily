//! FORK: Tauri command for the search panel.

use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};

use super::index::{self, Filters, Hit};
use crate::state::AppState;

#[derive(Debug, Serialize)]
pub struct SearchResponse {
    pub hits: Vec<Hit>,
    pub more: bool,
    /// The two characters wrapped around matched words in titles and snippets.
    pub mark_start: &'static str,
    pub mark_end: &'static str,
}

#[tauri::command]
pub async fn fork_search<R: Runtime>(
    app: AppHandle<R>,
    query: String,
    filters: Option<Filters>,
) -> Result<SearchResponse, String> {
    let state = app
        .try_state::<AppState>()
        .ok_or("The database is not ready yet.")?;
    let pool = state.db_manager.pool();
    // Pick up anything recorded or edited since the last search.
    if let Err(e) = index::sync(pool).await {
        log::error!("Search: index update failed: {}", e);
    }
    let found = index::search(pool, &query, &filters.unwrap_or_default()).await?;
    Ok(SearchResponse {
        hits: found.hits,
        more: found.more,
        mark_start: index::MARK_START,
        mark_end: index::MARK_END,
    })
}
