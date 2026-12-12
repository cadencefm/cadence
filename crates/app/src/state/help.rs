//! Help tabs and keyboard search. The tab survives dismissal, the filter does not.
use super::{CardMove, OverlayStack};
use crate::commands::{resolve_help_binding, HelpVerb};
use crate::preview_browser::{FilterCommand, FilterInput};
use crate::view::{HelpEntry, HelpTab, HelpView};
use crate::{KeyEvent, KeyEventKind};

#[derive(Clone, Debug, Default)]
pub struct HelpUiState {
    entries: Vec<HelpEntry>,
    tab: usize,
    query: String,
    filter: FilterInput,
}

pub(crate) enum HelpAction {
    Handled,
    ToggleTransport,
}

impl HelpUiState {
    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn searching(&self) -> bool {
        self.filter.searching()
    }

    pub(crate) fn clear_search(&mut self) -> bool {
        let active = self.searching() || !self.query.is_empty();
        self.filter.finish_search();
        self.query.clear();
        active
    }

    fn prepare(&mut self, entries: Vec<HelpEntry>, tab: Option<HelpTab>, scroll: usize) -> usize {
        self.entries = entries;
        self.clear_search();
        if let Some(index) = tab.and_then(|t| HelpTab::ALL.iter().position(|choice| *choice == t)) {
            self.tab = index;
        }
        scroll.min(self.entries().count().saturating_sub(1))
    }

    /// An active query searches across all tabs, including their names.
    pub(crate) fn entries(&self) -> impl Iterator<Item = &HelpEntry> {
        let active = HelpTab::ALL[self.tab];
        let query = self.query.trim().to_ascii_lowercase();
        self.entries.iter().filter(move |e| {
            if query.is_empty() {
                return active == HelpTab::All || e.tab == active;
            }
            query.split_whitespace().all(|token| {
                [e.category, &e.keys, e.summary, e.tab.label()]
                    .into_iter()
                    .any(|field| field.to_ascii_lowercase().contains(token))
            })
        })
    }

    pub(crate) fn view(&self, scroll: usize) -> HelpView {
        let entries: Vec<_> = self.entries().cloned().collect();
        HelpView {
            tabs: HelpTab::ALL
                .iter()
                .enumerate()
                .map(|(i, t)| (t.label(), i == self.tab))
                .collect(),
            active_tab: self.tab,
            query: self.query.clone(),
            searching: self.searching(),
            scroll: scroll.min(entries.len().saturating_sub(1)),
            total_entries: self.entries.len(),
            entries,
        }
    }
}

impl OverlayStack {
    pub(crate) fn prepare_help(
        &mut self,
        entries: Vec<HelpEntry>,
        tab: Option<HelpTab>,
        scroll: usize,
    ) -> usize {
        self.help.prepare(entries, tab, scroll)
    }

    pub(crate) fn close_help(&mut self) {
        if matches!(
            self.top(),
            Some(super::ActiveOverlay::Card {
                kind: super::OverlayCard::Help,
                ..
            })
        ) {
            self.help.clear_search();
            self.pop();
        }
    }

    pub(crate) fn begin_help_search(&mut self) {
        self.rows.invalidate();
        self.help.filter.begin_search(&self.help.query);
        self.scroll_card_to(0);
    }

    pub(crate) fn select_help_tab(&mut self, index: usize) {
        self.rows.invalidate();
        self.help.tab = index.min(HelpTab::ALL.len() - 1);
        self.scroll_card_to(0);
    }

    pub(crate) fn escape_help(&mut self) {
        if self.help.clear_search() {
            self.scroll_card_to(0);
        } else {
            self.pop();
        }
    }

    pub(crate) fn handle_help_key(&mut self, key: KeyEvent) -> HelpAction {
        const PAGE: usize = 8;
        let count = self.help.entries().count();
        let last = count.saturating_sub(1);
        let scroll = self.card_scroll().unwrap_or_default();
        if self.help.searching() {
            match self
                .help
                .filter
                .command(key, &self.help.query, scroll, || count, PAGE, 64)
            {
                FilterCommand::Query(query) => {
                    self.help.query = query;
                    self.scroll_card_to(0);
                }
                FilterCommand::Select(row) => self.scroll_card_to(row),
                FilterCommand::Action(_) => {}
            }
            return HelpAction::Handled;
        }
        let Some(binding) = resolve_help_binding(key.code) else {
            return HelpAction::Handled;
        };
        if key.kind == KeyEventKind::Repeat && !binding.repeatable {
            return HelpAction::Handled;
        }
        let tabs = HelpTab::ALL.len();
        match binding.verb {
            HelpVerb::Close => {
                self.help.clear_search();
                self.pop();
            }
            HelpVerb::StartSearch => self.begin_help_search(),
            HelpVerb::PrevTab => self.select_help_tab((self.help.tab + tabs - 1) % tabs),
            HelpVerb::NextTab => self.select_help_tab((self.help.tab + 1) % tabs),
            HelpVerb::TogglePlay => return HelpAction::ToggleTransport,
            HelpVerb::ScrollDown => self.move_card(CardMove::By(1), last),
            HelpVerb::ScrollUp => self.move_card(CardMove::By(-1), last),
            HelpVerb::ScrollTop => self.move_card(CardMove::Top, last),
            HelpVerb::ScrollBottom => self.move_card(CardMove::Bottom, last),
            HelpVerb::PageUp => self.move_card(CardMove::By(-(PAGE as isize)), last),
            HelpVerb::PageDown => self.move_card(CardMove::By(PAGE as isize), last),
        }
        HelpAction::Handled
    }
}
