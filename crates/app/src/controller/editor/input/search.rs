//! The material bank uses the accepted filter until a Search overlay stages a new one.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MaterialQuery(String);

pub(crate) enum SearchInput {
    Accept,
    Move(isize),
    Filter,
    Ignore,
}

impl MaterialQuery {
    pub(crate) fn visible_nodes<'a>(
        &'a self,
        project: &'a Project,
    ) -> impl Iterator<Item = &'a Node> {
        let counts = project.pointer_counts();
        project
            .nodes
            .iter()
            .filter(move |node| workspace::is_bank_material(node, &counts) && self.matches(node))
    }

    pub fn as_str(&self) -> &str {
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

impl OverlayStack {
    pub(in crate::controller::editor) fn search_key(
        &mut self,
        workspace: &mut workspace::Workspace,
        project: &Project,
        key: KeyEvent,
    ) -> Reply {
        match self.edit_search(key) {
            SearchInput::Accept => {
                if let Some((accepted, origin)) = self.take_search() {
                    workspace.accept_material_query(accepted);
                    workspace.push_navigation(origin);
                }
            }
            SearchInput::Move(delta) => {
                if let Some(query) = self.search_query() {
                    let nodes = query
                        .visible_nodes(project)
                        .map(|node| node.id)
                        .collect::<Vec<_>>();
                    let selected = workspace.step_bank_material(&nodes, delta);
                    workspace.select_library_material(selected);
                }
            }
            SearchInput::Filter => {
                workspace.reset_bank_filter();
                if let Some(query) = self.search_query() {
                    let mut visible = query.visible_nodes(project).map(|node| node.id);
                    let first = visible.next();
                    let selection = workspace.selection().node();
                    if first != selection && !visible.any(|id| Some(id) == selection) {
                        workspace.select_library_material(first);
                    }
                }
            }
            SearchInput::Ignore => {}
        }
        Reply::Done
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
        assert_eq!(
            app.editor().overlays().search_query().map(|q| q.as_str()),
            Some("bass")
        );
        assert_eq!(app.editor().workspace().bank().query().as_str(), "motif");
        assert!(app
            .editor()
            .visible_nodes(app.document().project())
            .any(|node| node.display_name().contains("Bass")));
        app.apply(
            app.overlay_stamp()
                .unwrap()
                .respond(crate::pointer::SheetOp::Dismiss),
        )
        .unwrap();
        assert!(app.editor().overlays().search_query().is_none());
        assert_eq!(app.editor().workspace().bank().query().as_str(), "motif");
        app.press_keys(["/", "b", "a", "s", "s", "Enter"]).unwrap();
        assert!(app.editor().overlays().search_query().is_none());
        assert_eq!(app.editor().workspace().bank().query().as_str(), "bass");
        app.press_keys(["Backspace"]).unwrap();
        assert_eq!(app.editor().workspace().bank().query().as_str(), "motif");
    }
}
