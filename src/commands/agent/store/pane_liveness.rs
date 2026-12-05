use std::cell::RefCell;
use std::collections::HashMap;

use crate::commands::agent::types::TmuxInfo;
use crate::infra::tmux::{self, PaneProcessInfo};

pub(super) trait SessionPaneState {
    fn is_alive(&self, info: &TmuxInfo) -> Option<bool>;
    fn belongs_to_session(&self, info: &TmuxInfo, session_id: &str) -> Option<bool>;
    fn recheck_belongs_to_session(&self, info: &TmuxInfo, session_id: &str) -> Option<bool>;
}

type PaneSessionSnapshot = HashMap<String, Option<String>>;

pub(super) struct CachedSessionPaneState<F> {
    list_panes: RefCell<F>,
    snapshots: RefCell<HashMap<Option<String>, Option<PaneSessionSnapshot>>>,
}

impl<F> CachedSessionPaneState<F>
where
    F: FnMut(Option<&str>) -> tmux::Result<Vec<PaneProcessInfo>>,
{
    pub(super) fn new(list_panes: F) -> Self {
        Self {
            list_panes: RefCell::new(list_panes),
            snapshots: RefCell::new(HashMap::new()),
        }
    }

    fn query(&self, socket_path: Option<&str>) -> Option<PaneSessionSnapshot> {
        let panes = match (self.list_panes.borrow_mut())(socket_path) {
            Ok(panes) => panes,
            Err(error) => {
                tracing::warn!(
                    event = "agent.store.cleanup.pane_query_failed",
                    ?socket_path,
                    error = %error,
                );
                return None;
            }
        };
        Some(
            panes
                .into_iter()
                .map(|pane| (pane.pane_id, pane.session_id))
                .collect(),
        )
    }

    fn with_cached_snapshot(
        &self,
        socket_path: Option<&str>,
        pane_id: &str,
        check: impl FnOnce(&PaneSessionSnapshot, &str) -> bool,
    ) -> Option<bool> {
        let key = socket_path.map(str::to_owned);
        if !self.snapshots.borrow().contains_key(&key) {
            let snapshot = self.query(socket_path);
            self.snapshots.borrow_mut().insert(key.clone(), snapshot);
        }
        self.snapshots
            .borrow()
            .get(&key)
            .and_then(Option::as_ref)
            .map(|snapshot| check(snapshot, pane_id))
    }

    fn matches_session(snapshot: &PaneSessionSnapshot, pane_id: &str, session_id: &str) -> bool {
        snapshot
            .get(pane_id)
            .is_some_and(|pane_session_id| pane_session_id.as_deref() == Some(session_id))
    }
}

impl<F> SessionPaneState for CachedSessionPaneState<F>
where
    F: FnMut(Option<&str>) -> tmux::Result<Vec<PaneProcessInfo>>,
{
    fn is_alive(&self, info: &TmuxInfo) -> Option<bool> {
        self.with_cached_snapshot(
            info.socket_path.as_deref(),
            &info.pane_id,
            |snapshot, pane_id| snapshot.contains_key(pane_id),
        )
    }

    fn belongs_to_session(&self, info: &TmuxInfo, session_id: &str) -> Option<bool> {
        self.with_cached_snapshot(
            info.socket_path.as_deref(),
            &info.pane_id,
            |snapshot, pane_id| Self::matches_session(snapshot, pane_id, session_id),
        )
    }

    fn recheck_belongs_to_session(&self, info: &TmuxInfo, session_id: &str) -> Option<bool> {
        self.query(info.socket_path.as_deref())
            .map(|snapshot| Self::matches_session(&snapshot, &info.pane_id, session_id))
    }
}
