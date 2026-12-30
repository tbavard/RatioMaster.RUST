//! The log page: the last 2000 lines, their filters, the selection and the follow mode.

use std::collections::{HashSet, VecDeque};
use std::rc::Rc;

use ratiomaster_app::log::LogEntryView;
use slint::{Color, Model, ModelRc, SharedString, VecModel};

use crate::{LogRow, Store};

const CAPACITY: usize = 2000;
pub const ALL_SOURCES: &str = "All sources";
const COLORS: [(u8, u8, u8); 8] = [
    (0x3B, 0x82, 0xF6),
    (0x14, 0xB8, 0xA6),
    (0xA8, 0x55, 0xF7),
    (0xEC, 0x48, 0x99),
    (0x84, 0xCC, 0x16),
    (0x06, 0xB6, 0xD4),
    (0x63, 0x66, 0xF1),
    (0xF4, 0x72, 0xB6),
];

pub fn matches(entry: &LogEntryView, source: &str, problems_only: bool, search: &str) -> bool {
    if problems_only && !entry.warning && !entry.error {
        return false;
    }
    if source != ALL_SOURCES && entry.source != source {
        return false;
    }
    let text = search.trim().to_lowercase();
    text.is_empty() || entry.message.to_lowercase().contains(&text) || entry.source.to_lowercase().contains(&text)
}

/// The sources of the log: the application, then every torrent in order of first appearance.
pub fn add_sources<'a>(sources: &mut Vec<String>, entries: impl IntoIterator<Item = &'a LogEntryView>) -> bool {
    let mut added = false;
    for entry in entries {
        if entry.is_torrent && !sources.contains(&entry.source) {
            sources.push(entry.source.clone());
            added = true;
        }
    }
    added
}

fn row(entry: &LogEntryView, selected: bool) -> LogRow {
    let (r, g, b) = COLORS[usize::from(entry.color_index) % COLORS.len()];
    LogRow {
        id: entry.id.as_str().into(),
        time: entry.time.as_str().into(),
        level: entry.level.as_str().into(),
        warning: entry.warning,
        error: entry.error,
        source: entry.source.as_str().into(),
        is_torrent: entry.is_torrent,
        color: Color::from_rgb_u8(r, g, b),
        message: entry.message.as_str().into(),
        selected,
    }
}

struct Filter {
    source: String,
    problems_only: bool,
    search: String,
}

pub struct LogModel {
    entries: VecDeque<LogEntryView>,
    sources: Vec<String>,
    source_model: Rc<VecModel<SharedString>>,
    visible: VecDeque<String>,
    rows: Rc<VecModel<LogRow>>,
    selection: HashSet<String>,
    anchor: Option<String>,
    scroll_request: i32,
}

impl LogModel {
    pub fn new(store: &Store<'_>) -> Self {
        let rows = Rc::new(VecModel::default());
        store.set_log_rows(ModelRc::from(rows.clone()));
        let sources = vec![ALL_SOURCES.to_owned(), "Application".to_owned()];
        let source_model = Rc::new(VecModel::from(
            sources
                .iter()
                .map(|s| SharedString::from(s.as_str()))
                .collect::<Vec<_>>(),
        ));
        store.set_log_sources(ModelRc::from(source_model.clone()));
        Self {
            entries: VecDeque::new(),
            sources,
            source_model,
            visible: VecDeque::new(),
            rows,
            selection: HashSet::new(),
            anchor: None,
            scroll_request: 0,
        }
    }

    fn filter(&self, store: &Store<'_>) -> Filter {
        let index = usize::try_from(store.get_log_source()).unwrap_or(0);
        Filter {
            source: self
                .sources
                .get(index)
                .cloned()
                .unwrap_or_else(|| ALL_SOURCES.to_owned()),
            problems_only: store.get_log_level() == 1,
            search: store.get_log_search().to_string(),
        }
    }

    pub fn append(&mut self, store: &Store<'_>, batch: Vec<LogEntryView>) {
        if batch.is_empty() {
            return;
        }
        if add_sources(&mut self.sources, &batch) {
            let known = self.source_model.row_count();
            for source in &self.sources[known..] {
                self.source_model.push(source.as_str().into());
            }
        }
        let filter = self.filter(store);
        for entry in batch {
            if matches(&entry, &filter.source, filter.problems_only, &filter.search) {
                self.visible.push_back(entry.id.clone());
                self.rows.push(row(&entry, false));
            }
            self.entries.push_back(entry);
        }
        while self.entries.len() > CAPACITY {
            if let Some(oldest) = self.entries.pop_front() {
                if self.visible.front() == Some(&oldest.id) {
                    self.visible.pop_front();
                    self.rows.remove(0);
                }
                self.selection.remove(&oldest.id);
            }
        }
        self.scroll_request += 1;
        store.set_log_scroll_request(self.scroll_request);
        self.footer(store);
    }

    pub fn rebuild(&mut self, store: &Store<'_>) {
        let filter = self.filter(store);
        let mut rows = Vec::new();
        self.visible.clear();
        for entry in &self.entries {
            if matches(entry, &filter.source, filter.problems_only, &filter.search) {
                self.visible.push_back(entry.id.clone());
                rows.push(row(entry, self.selection.contains(&entry.id)));
            }
        }
        self.rows.set_vec(rows);
        self.scroll_request += 1;
        store.set_log_scroll_request(self.scroll_request);
        self.footer(store);
    }

    fn footer(&self, store: &Store<'_>) {
        let (visible, total) = (self.visible.len(), self.entries.len());
        store.set_log_footer(if visible == total {
            format!("{visible} lines").into()
        } else {
            format!("{visible} of {total} lines").into()
        });
        store.set_log_empty_text(if total == 0 {
            "Nothing logged yet.".into()
        } else {
            "No log line matches.".into()
        });
    }

    pub fn clear(&mut self, store: &Store<'_>) {
        self.entries.clear();
        self.visible.clear();
        self.selection.clear();
        self.anchor = None;
        self.rows.set_vec(Vec::new());
        self.footer(store);
    }

    /// A click selects one line; with Ctrl it toggles the line, with Shift it selects the range from the last one.
    pub fn click(&mut self, id: &str, toggle: bool, range: bool) {
        let mut next: HashSet<String> = if toggle { self.selection.clone() } else { HashSet::new() };
        match self.anchor.as_ref().filter(|_| range) {
            Some(anchor) => {
                let a = self.visible.iter().position(|v| v == anchor);
                let b = self.visible.iter().position(|v| v == id);
                if let (Some(a), Some(b)) = (a, b) {
                    for between in self.visible.range(a.min(b)..=a.max(b)) {
                        next.insert(between.clone());
                    }
                }
            }
            None => {
                if !next.remove(id) {
                    next.insert(id.to_owned());
                }
                self.anchor = Some(id.to_owned());
            }
        }
        self.selection = next;
        for (index, id) in self.visible.iter().enumerate() {
            if let Some(mut line) = self.rows.row_data(index) {
                let selected = self.selection.contains(id);
                if line.selected != selected {
                    line.selected = selected;
                    self.rows.set_row_data(index, line);
                }
            }
        }
    }

    /// The selected lines, or every visible line when none is selected.
    pub fn chosen(&self) -> Vec<u64> {
        let picked: Vec<u64> = self
            .visible
            .iter()
            .filter(|id| self.selection.contains(*id))
            .filter_map(|id| id.parse().ok())
            .collect();
        if picked.is_empty() { self.visible_ids() } else { picked }
    }

    pub fn visible_ids(&self) -> Vec<u64> {
        self.visible.iter().filter_map(|id| id.parse().ok()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(source: &str, is_torrent: bool, warning: bool, error: bool, message: &str) -> LogEntryView {
        LogEntryView {
            id: "1".into(),
            time: "21:37:54".into(),
            level: "INFO".into(),
            warning,
            error,
            source: source.into(),
            is_torrent,
            color_index: 0,
            message: message.into(),
        }
    }

    #[test]
    fn only_warnings_and_errors_when_asked() {
        assert!(!matches(
            &entry("Application", false, false, false, "started"),
            ALL_SOURCES,
            true,
            ""
        ));
        assert!(matches(
            &entry("Application", false, true, false, "started"),
            ALL_SOURCES,
            true,
            ""
        ));
        assert!(matches(
            &entry("Application", false, false, true, "started"),
            ALL_SOURCES,
            true,
            ""
        ));
    }

    #[test]
    fn by_source() {
        let torrent = entry("Ubuntu", true, false, false, "started");
        assert!(matches(&torrent, "Ubuntu", false, ""));
        assert!(!matches(&torrent, "Application", false, ""));
        assert!(matches(
            &entry("Application", false, false, false, "started"),
            "Application",
            false,
            ""
        ));
    }

    #[test]
    fn the_search_looks_at_the_message_and_the_source() {
        assert!(matches(
            &entry("Application", false, false, false, "Announce failed"),
            ALL_SOURCES,
            false,
            " FAILED "
        ));
        assert!(matches(
            &entry("Ubuntu", true, false, false, "started"),
            ALL_SOURCES,
            false,
            "ubu"
        ));
        assert!(!matches(
            &entry("Application", false, false, false, "started"),
            ALL_SOURCES,
            false,
            "nothing"
        ));
    }

    #[test]
    fn torrent_sources_are_listed_once_in_order_of_appearance() {
        let entries = [
            entry("B", true, false, false, ""),
            entry("Application", false, false, false, ""),
            entry("A", true, false, false, ""),
            entry("B", true, false, false, ""),
        ];
        let mut sources = vec![ALL_SOURCES.to_owned(), "Application".to_owned()];
        assert!(add_sources(&mut sources, &entries));
        assert_eq!(sources, [ALL_SOURCES, "Application", "B", "A"]);
    }
}
