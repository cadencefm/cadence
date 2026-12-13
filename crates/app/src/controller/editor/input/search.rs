//! The material bank uses the accepted filter until a Search overlay stages a new one.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MaterialQuery(String);

pub(crate) enum SearchInput {
    Accept,
    Move(isize),
    Filter,
    Ignore,
}

impl MaterialQuery {
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn matches(&self, node: &Node) -> bool {
        self.0.is_empty()
            || matches_query(
                &self.0,
                &format!("{} {}", node.display_name(), kind_label(&node.body)),
            )
    }

    pub(crate) fn edit(&mut self, key: KeyEvent) -> SearchInput {
        match key.code {
            crate::commands::dialog::ACCEPT => return SearchInput::Accept,
            crate::commands::dialog::PREVIOUS => return SearchInput::Move(-1),
            crate::commands::dialog::NEXT => return SearchInput::Move(1),
            KeyCode::Backspace => {
                self.0.pop();
            }
            crate::commands::CLEAR_TEXT if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.0.clear()
            }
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

impl From<String> for MaterialQuery {
    fn from(query: String) -> Self {
        Self(query)
    }
}

impl App {
    pub(crate) fn cancel_material_search(&mut self) {
        if let Some((_, origin)) = self.editor.overlays.take_search() {
            self.restore_navigation(origin);
        }
    }

    pub(super) fn handle_search_overlay(&mut self, key: KeyEvent) -> Result<Outcome> {
        match self.editor.overlays.edit_search(key) {
            SearchInput::Accept => {
                if let Some((accepted, origin)) = self.editor.overlays.take_search() {
                    self.editor.workspace.accept_material_query(accepted);
                    self.editor.workspace.push_navigation(origin);
                }
            }
            SearchInput::Move(delta) => self.move_selection(delta),
            SearchInput::Filter => {
                self.editor.workspace.reset_bank_filter();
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
        app.press_keys(["/", "m", "o", "t", "i", "f", "Enter"])
            .unwrap();
        app.press_keys(["/", "b", "a", "s", "s"]).unwrap();
        assert_eq!(app.search_line(), Some("bass"));
        assert_eq!(app.query(), "motif");
        assert!(app
            .visible_nodes()
            .iter()
            .any(|node| node.display_name().contains("Bass")));
        app.apply_pointer_op(
            app.overlay_stamp()
                .unwrap()
                .respond(crate::pointer::SheetOp::Dismiss),
        )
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
