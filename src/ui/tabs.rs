//! Tab management for multiple open requests

use crate::models::{ApiRequest, ApiResponse};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A tab representing an open request
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenRequestTab {
    pub id: String,
    pub request: ApiRequest,
    #[serde(skip)]
    pub response: Option<ApiResponse>,
    pub is_modified: bool,
    pub collection_id: Option<String>,
    #[serde(skip)]
    pub pending: Option<(String, crate::http::Cancellation)>,
}

impl OpenRequestTab {
    pub fn new(request: ApiRequest) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            request,
            response: None,
            is_modified: false,
            collection_id: None,
            pending: None,
        }
    }

    pub fn title(&self) -> String {
        let prefix = if self.is_modified { "• " } else { "" };
        format!("{}{}", prefix, self.request.name)
    }
}

/// Tab manager
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TabManager {
    pub tabs: Vec<OpenRequestTab>,
    pub active_tab_idx: Option<usize>,
}

/// Shows the same query in the URL and in the parameter table. Editing either one rewrites
/// the other, so whatever only one of them holds would be lost on the first edit.
fn align_query(request: &mut ApiRequest) {
    let in_url = request
        .url
        .split('#')
        .next()
        .is_some_and(|u| u.contains('?'));
    let in_table = request.query_params.iter().any(|row| row.enabled);
    if in_url && !in_table {
        rustapi::http::sync_url_to_query_params(&request.url, &mut request.query_params);
    } else if in_table && !in_url {
        rustapi::http::sync_query_params_to_url(&mut request.url, &request.query_params);
    }
}
impl TabManager {
    pub fn new() -> Self {
        Self {
            tabs: vec![],
            active_tab_idx: None,
        }
    }

    /// Open a new tab with a request
    pub fn open_tab(&mut self, request: ApiRequest, collection_id: Option<String>) {
        if collection_id.is_some() {
            if let Some(idx) = self
                .tabs
                .iter()
                .position(|t| t.collection_id == collection_id && t.request.id == request.id)
            {
                self.active_tab_idx = Some(idx);
                return;
            }
        }
        let mut request = request;
        align_query(&mut request);
        let mut tab = OpenRequestTab::new(request);
        tab.collection_id = collection_id;
        self.tabs.push(tab);
        self.active_tab_idx = Some(self.tabs.len() - 1);
    }

    /// Close a tab by index
    pub fn close_tab(&mut self, idx: usize) {
        if idx < self.tabs.len() {
            let tab = self.tabs.remove(idx);
            if let Some((_, cancel)) = tab.pending {
                cancel.cancel();
            }

            // Adjust active tab
            if self.tabs.is_empty() {
                self.active_tab_idx = None;
            } else if let Some(active) = self.active_tab_idx {
                if active > idx {
                    self.active_tab_idx = Some(active - 1);
                } else if active == idx {
                    self.active_tab_idx = Some(idx.min(self.tabs.len() - 1));
                }
            }
        }
    }

    /// Get the active tab
    pub fn active_tab(&self) -> Option<&OpenRequestTab> {
        self.active_tab_idx.and_then(|idx| self.tabs.get(idx))
    }

    /// Get the active tab mutably
    pub fn active_tab_mut(&mut self) -> Option<&mut OpenRequestTab> {
        self.active_tab_idx.and_then(|idx| self.tabs.get_mut(idx))
    }

    /// Mark active tab as saved
    #[cfg(test)]
    pub fn mark_saved(&mut self) {
        if let Some(tab) = self.active_tab_mut() {
            tab.is_modified = false;
        }
    }

    /// Check if there are any tabs
    #[cfg(test)]
    pub fn has_tabs(&self) -> bool {
        !self.tabs.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn three_tabs() -> TabManager {
        let mut manager = TabManager::new();
        for name in ["first", "second", "third"] {
            manager.open_tab(ApiRequest::new(name), None);
        }
        manager
    }

    #[test]
    fn saved_request_reuses_its_existing_tab() {
        let mut manager = TabManager::new();
        let saved = ApiRequest::new("saved");
        manager.open_tab(saved.clone(), Some("collection".into()));
        manager.open_tab(ApiRequest::new("unsaved"), None);
        manager.open_tab(saved, Some("collection".into()));
        assert_eq!(manager.tabs.len(), 2);
        assert_eq!(manager.active_tab_idx, Some(0));
    }

    #[test]
    fn closing_earlier_tab_preserves_active_request() {
        let mut manager = three_tabs();
        manager.close_tab(0);
        assert_eq!(manager.active_tab_idx, Some(1));
        assert_eq!(manager.active_tab().unwrap().request.name, "third");
    }

    #[test]
    fn closing_active_tab_selects_neighbor() {
        let mut manager = three_tabs();
        manager.active_tab_idx = Some(1);
        manager.close_tab(1);
        assert_eq!(manager.active_tab().unwrap().request.name, "third");
        manager.close_tab(1);
        assert_eq!(manager.active_tab().unwrap().request.name, "first");
    }

    #[test]
    fn closing_last_tab_clears_selection_and_invalid_close_is_noop() {
        let mut manager = three_tabs();
        manager.close_tab(99);
        assert_eq!(manager.tabs.len(), 3);
        while manager.has_tabs() {
            manager.close_tab(0);
        }
        assert!(manager.active_tab().is_none());
        assert_eq!(manager.active_tab_idx, None);
    }

    #[test]
    fn tab_titles_track_saved_state() {
        let mut manager = three_tabs();
        manager.active_tab_mut().unwrap().is_modified = true;
        assert_eq!(manager.active_tab().unwrap().title(), "• third");
        manager.mark_saved();
        assert_eq!(manager.active_tab().unwrap().title(), "third");
    }

    #[test]
    fn unsaved_tabs_have_unique_identity() {
        let manager = three_tabs();
        assert_ne!(manager.tabs[0].id, manager.tabs[1].id);
    }

    #[test]
    fn closing_a_tab_without_an_active_selection_is_safe() {
        let mut manager = three_tabs();
        manager.active_tab_idx = None;
        manager.close_tab(0);
        manager.mark_saved();
        assert_eq!(manager.tabs.len(), 2);
        assert!(manager.active_tab_idx.is_none());
    }
}
