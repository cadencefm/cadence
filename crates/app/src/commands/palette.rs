//! Rank an immutable command snapshot. The selected row returns its original command.
use super::{
    available::{Entry, Group},
    StudioCommand,
};
use crate::{preview_browser::FilterPicker, KeyEvent};

const QUERY_BYTES: usize = 2048;

/// Semantic accent tone for an Action Palette category pill.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaletteCategoryTone {
    #[default]
    Focus,
    Routing,
    Modulation,
    Playhead,
    Edit,
}

impl From<Group> for PaletteCategoryTone {
    fn from(group: Group) -> Self {
        use Group::*;
        match group {
            Song | Author => Self::Routing,
            Sound | Fx | Rack => Self::Modulation,
            Transport | Section => Self::Playhead,
            Mixer | Edit => Self::Edit,
            App | Arrange | Audio | Create | Effect | File | Lane | Layout | Lens | Live
            | Material | Midi | Modulation | Theme | View => Self::Focus,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PaletteItemView {
    pub category: &'static str,
    pub category_tone: PaletteCategoryTone,
    pub label: String,
    pub detail: String,
    pub shortcut: String,
    pub selected: bool,
}

#[derive(Clone, Debug)]
pub struct PaletteView {
    pub query: String,
    pub items: Vec<PaletteItemView>,
    pub cursor: usize,
    pub scroll_offset: Option<usize>,
    pub total_matches: usize,
    pub hints: Vec<(String, String)>,
}

/// Freeze action identities while the palette is open. Playback changes
/// must never reorder the rows under a pointer or a keyboard selection.
#[derive(Clone, Debug)]
pub(crate) struct PaletteState {
    list: FilterPicker<Entry>,
    matches: Vec<usize>,
}

impl PaletteState {
    pub(super) fn new(entries: Vec<Entry>) -> Self {
        let mut state = Self {
            list: FilterPicker::new(entries, 0),
            matches: Vec::new(),
        };
        state.rank();
        state
    }

    fn len(&self) -> usize {
        self.matches.len()
    }

    fn rank(&mut self) {
        self.list.cursor = 0;
        self.list.scroll_offset = None;
        let query = self.list.query.trim().to_lowercase();
        if query.is_empty() {
            self.matches = (0..self.list.entries.len()).collect();
            return;
        }
        let mut ranked: Vec<_> = self
            .list
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, entry)| {
                match_rank(&query, entry).map(|rank| (std::cmp::Reverse(rank), i))
            })
            .collect();
        ranked.sort_unstable();
        self.matches = ranked.into_iter().map(|(_, i)| i).collect();
    }
    pub(crate) fn query(&self) -> &str {
        &self.list.query
    }

    pub(crate) fn reset_scroll(&mut self) {
        self.list.scroll_offset = None;
    }

    pub(crate) fn scroll(&mut self, delta: isize) {
        self.list.step_scroll(delta, self.len());
    }

    fn step(&mut self, delta: isize) {
        if self.len() > 0 {
            self.list.cursor =
                (self.list.cursor as isize + delta).rem_euclid(self.len() as isize) as usize;
            self.reset_scroll();
        }
    }

    pub(crate) fn select(&mut self, row: usize, activate: bool) -> Selection {
        if self.list.select_row(row, self.len()) && activate {
            self.accept()
        } else {
            Selection::Continue
        }
    }

    fn accept(&self) -> Selection {
        match self.matches.get(self.list.cursor) {
            Some(index) => Selection::Run(self.list.entries[*index].command()),
            None => Selection::NoMatch(self.query().trim().to_owned()),
        }
    }

    pub(crate) fn handle_key(&mut self, key: KeyEvent) -> Selection {
        use super::dialog::SearchKey;
        match SearchKey::resolve(key) {
            Some(SearchKey::Cancel) => return Selection::Cancel,
            Some(SearchKey::Accept) => return self.accept(),
            Some(SearchKey::Move(delta)) => self.step(delta),
            Some(SearchKey::Clear) => {
                self.list.query.clear();
                self.rank();
            }
            Some(SearchKey::Backspace) => {
                self.list.query.pop();
                self.rank();
            }
            Some(SearchKey::Type(c)) if self.list.query.len() + c.len_utf8() <= QUERY_BYTES => {
                self.list.query.push(c);
                self.rank();
            }
            _ => {}
        }
        Selection::Continue
    }

    pub(crate) fn view(&self) -> PaletteView {
        let items = self
            .matches
            .iter()
            .enumerate()
            .map(|(i, &index)| {
                let entry = &self.list.entries[index];
                PaletteItemView {
                    category: entry.category.label(),
                    category_tone: entry.category.into(),
                    label: entry.label.clone(),
                    detail: entry.detail.clone(),
                    shortcut: entry.shortcut.clone(),
                    selected: i == self.list.cursor,
                }
            })
            .collect();
        PaletteView {
            query: self.list.query.clone(),
            items,
            cursor: self.list.cursor,
            scroll_offset: self.list.scroll_offset,
            total_matches: self.len(),
            hints: Vec::new(),
        }
    }
}

pub(crate) enum Selection {
    Continue,
    Cancel,
    NoMatch(String),
    Run(StudioCommand),
}

/// Lexicographic ranking keeps even a long fuzzy match below a direct title hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum MatchBand {
    Subtitle,
    Badge,
    Subsequence,
    AllTokens,
    Substring,
    WordBoundary,
    Prefix,
    Exact,
}

fn match_rank(query: &str, entry: &Entry) -> Option<(MatchBand, i32)> {
    use MatchBand::*;
    let label = entry.label.to_lowercase();
    let band = if label == query {
        Exact
    } else if label.starts_with(query) {
        Prefix
    } else if label.match_indices(query).any(|(i, _)| {
        label[..i]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric())
    }) {
        WordBoundary
    } else if label.contains(query) {
        Substring
    } else if query.split_whitespace().all(|t| label.contains(t)) {
        AllTokens
    } else if query
        .split_whitespace()
        .all(|t| score_token(t, &label).is_some())
    {
        Subsequence
    } else {
        let badges = format!(
            "{label} {} {}",
            entry.category.label().to_lowercase(),
            entry.shortcut.to_lowercase()
        );
        if query.split_whitespace().all(|t| badges.contains(t)) {
            Badge
        } else {
            let extra = format!(
                "{badges} {} {}",
                entry.keywords.to_lowercase(),
                entry.detail.to_lowercase()
            );
            if !query
                .split_whitespace()
                .all(|t| score_token(t, &extra).is_some())
            {
                return None;
            }
            Subtitle
        }
    };
    let relevance = query
        .split_whitespace()
        .filter_map(|t| score_token(t, &label))
        .sum::<i32>();
    Some((band, relevance + entry.priority()))
}

fn score_token(needle: &str, haystack: &str) -> Option<i32> {
    if haystack == needle {
        return Some(240);
    }
    if haystack.starts_with(needle) {
        return Some(190);
    }
    if let Some(pos) = haystack.find(needle) {
        let at_word_start = pos == 0
            || haystack[..pos]
                .chars()
                .next_back()
                .is_some_and(|c| !c.is_ascii_alphanumeric());
        return Some(if at_word_start { 150 } else { 110 } - (pos as i32).min(40));
    }
    // Subsequence match with word-boundary & adjacency bonuses.
    let hay_chars: Vec<char> = haystack.chars().collect();
    let mut h_idx = 0usize;
    let mut last_match: Option<usize> = None;
    let mut score = 40i32;
    for nc in needle.chars() {
        let mut found = None;
        for (i, &hc) in hay_chars.iter().enumerate().skip(h_idx) {
            if hc == nc {
                found = Some(i);
                break;
            }
        }
        let pos = found?;
        if last_match.is_some_and(|prev| prev + 1 == pos) {
            score += 14;
        }
        if pos == 0 || !hay_chars[pos - 1].is_ascii_alphanumeric() {
            score += 12;
        }
        score -= (pos.saturating_sub(h_idx) as i32).min(8);
        last_match = Some(pos);
        h_idx = pos + 1;
    }
    Some(score)
}

#[cfg(test)]
mod ranking_tests {
    use super::super::available::Catalog;
    use super::*;
    use crate::{App, Project};
    use cadence_core::mixer::EffectKindTag;

    #[test]
    fn distortion_search_inserts_drive_on_the_advertised_rack() {
        let mut app = App::new_in_memory(Project::demo(), "palette.json".into()).unwrap();
        let rack = app.editor().workspace().selection().rack();
        let before = app.document().project().clone();
        app.studio(crate::StudioCommand::OpenPalette).unwrap();
        app.press_keys([crate::KeyStep::text("distortion")])
            .unwrap();
        let row = app
            .projection(&Default::default())
            .palette()
            .unwrap()
            .items
            .iter()
            .position(|item| item.label == "Add Effect: Drive")
            .unwrap();
        for _ in 0..row {
            app.press_key("Down").unwrap();
        }
        app.press_key("Enter").unwrap();
        assert_eq!(
            app.document()
                .project()
                .rack_chain(rack)
                .unwrap()
                .last()
                .unwrap()
                .kind
                .tag(),
            EffectKindTag::Drive
        );
        app.author(crate::HistoryStep::Undo).unwrap();
        assert_eq!(app.document().project(), &before);
    }

    #[test]
    fn title_match_bands_dominate_other_metadata() {
        let app = App::new_in_memory(Project::demo(), "palette.json".into()).unwrap();
        let mut entry = Catalog::entries(&app.commands()).remove(0);
        let mut previous = None;
        for (label, shortcut, detail) in [
            ("bass note", "", ""),
            ("Bass Note level", "", ""),
            ("Move bass note", "", ""),
            ("Subbass note", "", ""),
            ("Note on bass", "", ""),
            ("Basic sides north entry", "", ""),
            ("Set gain", "Bass Note", ""),
            ("Set gain", "", "Bass note"),
        ] {
            entry.label = label.into();
            entry.shortcut = shortcut.into();
            entry.detail = detail.into();
            let band = match_rank("bass note", &entry).unwrap().0;
            if let Some(higher) = previous {
                assert!(higher > band, "{higher:?} before {band:?}");
            }
            previous = Some(band);
        }
    }
}
