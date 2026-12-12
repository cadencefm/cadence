//! The material bank uses the accepted filter until a Search overlay stages a new one.
use super::*;
use crate::state::ActiveOverlay;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MaterialQuery(String);

enum SearchInput {
    Accept,
    Move(isize),
    Filter,
    Ignore,
}

impl MaterialQuery {
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn visible_nodes<'a>(&self, project: &'a Project) -> Vec<&'a Node> {
        let counts = project.pointer_counts();
        project
            .nodes
            .iter()
            .filter(|node| {
                node.is_named() || counts.get(&node.id).copied().unwrap_or_default() >= 2
            })
            .filter(|node| {
                self.0.is_empty()
                    || matches_query(
                        &self.0,
                        &format!("{} {}", node.display_name(), kind_label(&node.body)),
                    )
            })
            .collect()
    }

    fn edit(&mut self, key: KeyEvent) -> SearchInput {
        match key.code {
            KeyCode::Enter => return SearchInput::Accept,
            KeyCode::Up => return SearchInput::Move(-1),
            KeyCode::Down => return SearchInput::Move(1),
            KeyCode::Backspace => {
                self.0.pop();
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => self.0.clear(),
            KeyCode::Char(c)
                if !c.is_control()
                    && !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
                    && self.0.chars().count() < 80 =>
            {
                self.0.push(c)
            }
            _ => return SearchInput::Ignore,
        }
        SearchInput::Filter
    }
}

impl Input {
    pub(crate) fn set_material_query(&mut self, query: String) {
        self.material_query = MaterialQuery(query);
    }

    pub(crate) fn clear_material_query(&mut self) {
        self.material_query.0.clear();
    }
}

impl App {
    pub(crate) fn cancel_material_search(&mut self) {
        if let Some((_, origin)) = self.overlays.take_search() {
            self.restore_navigation(origin);
        }
    }

    pub(super) fn handle_search_overlay(&mut self, key: KeyEvent) -> Result<Outcome> {
        let Some(ActiveOverlay::Search { query, .. }) = self.overlays.top_mut() else {
            return Ok(Outcome::default());
        };
        match query.edit(key) {
            SearchInput::Accept => {
                if let Some((accepted, origin)) = self.overlays.take_search() {
                    self.input.accept_material_query(accepted);
                    self.workspace.push_navigation(origin);
                }
            }
            SearchInput::Move(delta) => self.move_selection(delta),
            SearchInput::Filter => {
                self.workspace.view_mut().bank_material_scroll = 0;
                self.workspace.view_mut().bank_material_follow_selection = true;
                let visible = self.visible_nodes();
                if !visible
                    .iter()
                    .any(|node| Some(node.id) == self.selected_node())
                {
                    self.select_library_node(visible.first().map(|node| node.id));
                }
            }
            SearchInput::Ignore => {}
        }
        Ok(Outcome::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_search_keeps_the_accepted_filter_until_submit_and_can_restore_it() {
        let mut app = App::new_in_memory(Project::demo(), "bank.json".into()).unwrap();
        app.set_query("motif");
        app.press_keys(["/", "b", "a", "s", "s"]).unwrap();
        assert_eq!(app.search_line(), Some("bass"));
        assert_eq!(app.query(), "motif");
        assert!(app
            .visible_nodes()
            .iter()
            .any(|node| node.display_name().contains("Bass")));
        app.apply_pointer_op(crate::pointer::OverlayOp::DismissOverlay)
            .unwrap();
        assert!(app.search_line().is_none());
        assert_eq!(app.query(), "motif");
        app.press_keys(["/", "b", "a", "s", "s", "Enter"]).unwrap();
        assert!(app.search_line().is_none());
        assert_eq!(app.query(), "bass");
        app.press_keys(["Backspace"]).unwrap();
        assert_eq!(app.query(), "motif");
    }
}
