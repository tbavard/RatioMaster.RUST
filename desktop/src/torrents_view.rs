//! The torrent list as the interface shows it: filter, search, selection and the options being edited.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use ratiomaster_app::torrents::{TorrentOptions, TorrentStatus, TorrentTotals, TorrentView, TorrentsUpdate};
use slint::{Model, ModelRc, VecModel};

use crate::ui::Families;
use crate::{Draft, Filter, Status, Store, TorrentRow, Totals};

pub fn matches(name: &str, status: TorrentStatus, filter: Filter, search: &str) -> bool {
    let status_ok = match filter {
        Filter::All => true,
        Filter::Active => status == TorrentStatus::Active,
        Filter::Errors => matches!(status, TorrentStatus::Retrying | TorrentStatus::Refused),
        Filter::Stopped => status == TorrentStatus::Stopped,
    };
    let text = search.trim().to_lowercase();
    status_ok && (text.is_empty() || name.to_lowercase().contains(&text))
}

fn status(status: TorrentStatus) -> Status {
    match status {
        TorrentStatus::Active => Status::Active,
        TorrentStatus::Retrying => Status::Retrying,
        TorrentStatus::Refused => Status::Refused,
        TorrentStatus::Stopped => Status::Stopped,
    }
}

#[allow(clippy::cast_possible_truncation)]
fn row(view: &TorrentView, selected: bool) -> TorrentRow {
    TorrentRow {
        id: view.id.as_str().into(),
        name: view.name.as_str().into(),
        sub_line: view.sub_line.as_str().into(),
        details: view.details.as_str().into(),
        details_tooltip: view.details_tooltip.as_str().into(),
        status: status(view.status),
        not_started: view.not_started,
        status_label: view.status_label.as_str().into(),
        status_line: view.status_line.as_str().into(),
        status_tooltip: view.status_tooltip.as_str().into(),
        accessible_name: view.accessible_name.as_str().into(),
        upload_rate_text: view.upload_rate_text.as_str().into(),
        download_rate_text: view.download_rate_text.as_str().into(),
        upload_rate_line: view.upload_rate_line.as_str().into(),
        download_rate_line: view.download_rate_line.as_str().into(),
        progress: view.progress_percent as f32,
        progress_line: view.progress_line.as_str().into(),
        is_incomplete: view.is_incomplete,
        uploaded_text: view.uploaded_text.as_str().into(),
        downloaded_text: view.downloaded_text.as_str().into(),
        ratio_text: view.ratio_text.as_str().into(),
        swarm_text: view.swarm_text.as_str().into(),
        elapsed_text: view.elapsed_text.as_str().into(),
        next_announce_text: view.next_announce_text.as_str().into(),
        all_time_text: view.all_time_text.as_str().into(),
        announce_countdown: view.announce_countdown.as_str().into(),
        announce_label: view.announce_label.as_str().into(),
        is_running: view.is_running,
        can_start: view.can_start,
        can_stop: view.can_stop,
        can_announce: view.can_announce,
        has_error: view.has_error,
        error_is_refusal: view.error_is_refusal,
        error_title: view.error_title.as_str().into(),
        error_text: view.error_text.as_str().into(),
        peer_id_problem: view.peer_id_problem.as_str().into(),
        identity_status: view.identity_status.as_str().into(),
        selected,
    }
}

fn totals(totals: &TorrentTotals) -> Totals {
    let count = |n: u32| i32::try_from(n).unwrap_or(i32::MAX);
    Totals {
        upload_text: totals.upload_text.as_str().into(),
        download_text: totals.download_text.as_str().into(),
        sent_text: totals.sent_text.as_str().into(),
        all: count(totals.all),
        active: count(totals.active),
        errors: count(totals.errors),
        stopped: count(totals.stopped),
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
pub fn draft_of(options: &TorrentOptions, families: &Families) -> Draft {
    let (family, version) = families.resolve(&options.client_name);
    Draft {
        family: family as i32,
        version: version as i32,
        upload: options.upload_rate_kib as f32,
        download: options.download_rate_kib as f32,
        initial: options.initial_percent as f32,
        stop_kind: options.stop_kind_index as i32,
        stop_value: options.stop_value as f32,
        peer_id: options.custom_peer_id.as_str().into(),
        key: options.custom_key.as_str().into(),
        port: options.custom_port as f32,
        num_want: options.custom_num_want as f32,
    }
}

fn exact(value: f32) -> f64 {
    (f64::from(value) * 100.0).round() / 100.0
}

pub fn options_of(draft: &Draft, families: &Families, current: &TorrentOptions) -> TorrentOptions {
    TorrentOptions {
        client_name: families
            .name(draft.family, draft.version)
            .unwrap_or_else(|| current.client_name.clone()),
        upload_rate_kib: exact(draft.upload),
        download_rate_kib: exact(draft.download),
        initial_percent: exact(draft.initial),
        stop_kind_index: i64::from(draft.stop_kind),
        stop_value: exact(draft.stop_value),
        custom_peer_id: draft.peer_id.to_string(),
        custom_key: draft.key.to_string(),
        custom_port: exact(draft.port),
        custom_num_want: exact(draft.num_want),
    }
}

pub struct TorrentsModel {
    views: HashMap<String, TorrentView>,
    order: Vec<String>,
    totals: TorrentTotals,
    visible: Vec<String>,
    rows: Rc<VecModel<TorrentRow>>,
    pub selected: Option<String>,
    shown_selected: Option<String>,
    draft_id: Option<String>,
    pub sent: Option<TorrentOptions>,
}

impl TorrentsModel {
    pub fn new(store: &Store<'_>) -> Self {
        let rows = Rc::new(VecModel::default());
        store.set_rows(ModelRc::from(rows.clone()));
        Self {
            views: HashMap::new(),
            order: Vec::new(),
            totals: TorrentTotals::default(),
            visible: Vec::new(),
            rows,
            selected: None,
            shown_selected: None,
            draft_id: None,
            sent: None,
        }
    }

    pub fn selected_view(&self) -> Option<&TorrentView> {
        self.selected.as_deref().and_then(|id| self.views.get(id))
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    /// Takes the changes of the manager; gives the torrents whose view changed.
    pub fn apply(&mut self, update: TorrentsUpdate) -> HashSet<String> {
        let mut changed = HashSet::new();
        for id in update.removed {
            self.views.remove(&id);
        }
        for view in update.updated {
            changed.insert(view.id.clone());
            self.views.insert(view.id.clone(), view);
        }
        if let Some(order) = update.order {
            self.order = order;
        }
        self.totals = update.totals;
        changed
    }

    /// Shows the list again; only the rows of `changed` are rebuilt when the visible list is the same.
    pub fn refresh(&mut self, store: &Store<'_>, families: &Families, changed: Option<&HashSet<String>>) {
        let filter = store.get_filter();
        let search = store.get_search().to_string();
        let visible: Vec<String> = self
            .order
            .iter()
            .filter(|id| {
                self.views
                    .get(*id)
                    .is_some_and(|v| matches(&v.name, v.status, filter, &search))
            })
            .cloned()
            .collect();
        if !self.selected.as_ref().is_some_and(|id| visible.contains(id)) {
            self.selected = visible.first().cloned();
        }

        let selection_moved = self.shown_selected != self.selected;
        if visible == self.visible && changed.is_some() {
            for (index, id) in visible.iter().enumerate() {
                let touched = changed.is_some_and(|c| c.contains(id))
                    || (selection_moved
                        && (self.shown_selected.as_ref() == Some(id) || self.selected.as_ref() == Some(id)));
                if touched && let Some(view) = self.views.get(id) {
                    self.rows
                        .set_row_data(index, row(view, self.selected.as_ref() == Some(id)));
                }
            }
        } else {
            let rows: Vec<TorrentRow> = visible
                .iter()
                .filter_map(|id| self.views.get(id).map(|v| row(v, self.selected.as_ref() == Some(id))))
                .collect();
            self.rows.set_vec(rows);
        }
        self.visible = visible;
        self.shown_selected = self.selected.clone();

        let count = self.order.len();
        store.set_torrent_count(i32::try_from(count).unwrap_or(i32::MAX));
        store.set_empty_list_text(if search.trim().is_empty() {
            "No torrents in this view.".into()
        } else {
            "No torrents match this search.".into()
        });
        let all = || self.order.iter().filter_map(|id| self.views.get(id));
        store.set_any_can_start(all().any(|v| v.can_start));
        store.set_any_can_stop(all().any(|v| v.can_stop));
        store.set_any_can_announce(all().any(|v| v.can_announce));
        store.set_totals(totals(&self.totals));

        match self.selected_view().cloned() {
            Some(view) => {
                store.set_selected(row(&view, true));
                store.set_has_selected(true);
                let index = self.visible.iter().position(|id| Some(id) == self.selected.as_ref());
                store.set_selected_index(index.and_then(|i| i32::try_from(i).ok()).unwrap_or(-1));
                // A new selection, or a change made elsewhere (identity read from a client), replaces the draft.
                if self.draft_id.as_deref() != Some(view.id.as_str()) || self.sent.as_ref() != Some(&view.options) {
                    store.set_draft(draft_of(&view.options, families));
                    self.draft_id = Some(view.id.clone());
                    self.sent = Some(view.options.clone());
                }
            }
            None => {
                store.set_selected(TorrentRow::default());
                store.set_has_selected(false);
                store.set_selected_index(-1);
                self.draft_id = None;
                self.sent = None;
            }
        }
    }

    pub fn select(&mut self, id: &str) {
        if self.views.contains_key(id) {
            self.selected = Some(id.to_owned());
        }
    }

    pub fn move_selection(&mut self, delta: i32) {
        if self.visible.is_empty() {
            return;
        }
        let index = self
            .selected
            .as_ref()
            .and_then(|id| self.visible.iter().position(|v| v == id));
        let last = self.visible.len() - 1;
        let next = match (index, delta > 0) {
            (None, _) => 0,
            (Some(i), true) => (i + 1).min(last),
            (Some(i), false) => i.saturating_sub(1),
        };
        self.selected = Some(self.visible[next].clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_filters_follow_the_status() {
        assert!(matches("a", TorrentStatus::Active, Filter::Active, ""));
        assert!(matches("a", TorrentStatus::Retrying, Filter::Errors, ""));
        assert!(matches("a", TorrentStatus::Refused, Filter::Errors, ""));
        assert!(!matches("a", TorrentStatus::Stopped, Filter::Active, ""));
        assert!(matches("a", TorrentStatus::Stopped, Filter::Stopped, ""));
        assert!(matches("a", TorrentStatus::Refused, Filter::All, ""));
    }

    #[test]
    fn the_search_is_trimmed_and_ignores_case() {
        assert!(matches("Ubuntu 24.04", TorrentStatus::Active, Filter::All, "  ubuntu "));
        assert!(!matches("Ubuntu 24.04", TorrentStatus::Active, Filter::All, "debian"));
    }
}
