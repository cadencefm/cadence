use crate::controller::dispatch::SelectionEdit;
use crate::*;
pub(crate) mod arrangement;
pub(in crate::controller) mod authoring;
pub(crate) mod browser;
pub(in crate::controller) mod control;
pub(crate) mod editing;
pub(crate) mod file_hub;
pub(crate) mod groove_browser;
pub(crate) mod input;
pub(in crate::controller) mod links;
pub(in crate::controller) mod macros;
pub(crate) mod navigation;
pub mod phrase_bloom;
pub(crate) mod picker;
pub mod pointer;
pub(crate) mod preset_browser;
pub mod rack;
pub mod radial;
pub(crate) mod sample_deck;
pub mod selection;
pub(crate) mod song_props;
pub(crate) mod value_editor;
pub(in crate::controller) mod verbs;
pub(crate) mod workspace;
pub(crate) mod zones;

pub(in crate::controller) mod owner;
pub use owner::Editor;
pub(super) use owner::SuspendedView;

pub(in crate::controller) enum RowAction {
    Open,
    Reset,
    Click(i8),
    Drag(i8),
}

impl Editor {
    pub fn show_help(&self) -> bool {
        matches!(
            self.overlays().top(),
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Help,
                ..
            })
        )
    }
    pub fn show_settings(&self) -> bool {
        matches!(self.overlays().top(), Some(ActiveOverlay::Settings))
    }
    #[inline]
    pub fn is_normal(&self) -> bool {
        self.overlays().is_empty() && self.input().mode() == WorkspaceMode::Normal
    }
    #[inline]
    pub fn show_inspection(&self) -> bool {
        matches!(
            self.overlays().top(),
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Inspect | OverlayCard::Assets,
                ..
            })
        )
    }
    pub fn show_assets(&self) -> bool {
        matches!(
            self.overlays().top(),
            Some(ActiveOverlay::Card {
                kind: OverlayCard::Assets,
                ..
            })
        )
    }
    pub fn is_transport_prefix(&self) -> bool {
        self.overlays()
            .radial()
            .is_some_and(|r| r.leader() == Some(RadialLeader::Transport))
    }
    pub fn is_window_prefix(&self) -> bool {
        self.overlays()
            .radial()
            .is_some_and(|r| r.leader() == Some(RadialLeader::Window))
    }
    pub fn deck_active(&self) -> bool {
        self.workspace().deck_visible() && self.workspace().detail() != Detail::None
    }
    /// Whether the Take deck currently has focus.
    pub fn take_focused(&self) -> bool {
        self.workspace().focused_deck_kind() == Some(DeckKind::Take)
    }
    /// Whether the Relationship / Patchbay Graph deck currently has focus.
    pub fn graph_focused(&self) -> bool {
        self.workspace().focused_deck_kind() == Some(DeckKind::Graph)
    }
    /// Whether the Assignable Project Macros deck currently has focus.
    pub fn macros_focused(&self) -> bool {
        self.workspace().focused_deck_kind() == Some(DeckKind::Macros)
    }

    pub fn deck_focused(&self) -> bool {
        self.workspace()
            .layout()
            .focused()
            .is_some_and(|d| d.kind.is_object())
    }
    pub fn detail_rack(&self) -> Option<RackRef> {
        match self.workspace().detail() {
            Detail::Rack(r) => Some(r),
            _ => None,
        }
    }
    pub fn visible_nodes<'a>(
        &'a self,
        project: &'a Project,
    ) -> impl Iterator<Item = &'a Node> + 'a {
        self.overlays()
            .search_query()
            .unwrap_or_else(|| self.workspace().bank().query())
            .visible_nodes(project)
    }
}
