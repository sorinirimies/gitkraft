//! Keys for the branch sheet: type to search, Up/Down to move, Tab to add the remote branches,
//! Enter to check out, Esc to close.

use crossterm::event::{KeyCode, KeyEvent};
use gitkraft_core::BranchType;

use crate::app::{App, text_matches};

/// Opens the sheet with an empty search.
pub fn open(app: &mut App) {
    if app.tab().branches.is_empty() {
        app.tab_mut().status_message = Some("No branches".into());
        return;
    }
    app.sheet_open = true;
    app.sheet_query.clear();
    app.sheet_selected = 0;
}

/// Indices into the branch list shown by the sheet: the local branches, then (expanded) the
/// remote ones, all matching the search.
#[must_use]
pub fn rows(app: &App) -> Vec<usize> {
    let tab = app.tab();
    let pick = |kind: BranchType| {
        tab.branches
            .iter()
            .enumerate()
            .filter(move |(_, b)| b.branch_type == kind)
            .filter(|(_, b)| text_matches(&b.name, &app.sheet_query))
            .map(|(i, _)| i)
            .collect::<Vec<_>>()
    };
    let mut out = pick(BranchType::Local);
    if app.sheet_expanded {
        out.extend(pick(BranchType::Remote));
    }
    out
}

/// Handles one key while the sheet is open.
pub fn handle_key(app: &mut App, key: KeyEvent) {
    let n = rows(app).len();
    match key.code {
        KeyCode::Esc => app.sheet_open = false,
        KeyCode::Tab => {
            app.sheet_expanded = !app.sheet_expanded;
            app.sheet_selected = 0;
        }
        KeyCode::Up if n > 0 => app.sheet_selected = (app.sheet_selected + n - 1) % n,
        KeyCode::Down if n > 0 => app.sheet_selected = (app.sheet_selected + 1) % n,
        KeyCode::Backspace => {
            app.sheet_query.pop();
            app.sheet_selected = 0;
        }
        KeyCode::Char(c) => {
            app.sheet_query.push(c);
            app.sheet_selected = 0;
        }
        KeyCode::Enter => {
            if let Some(&i) = rows(app).get(app.sheet_selected) {
                app.sheet_open = false;
                app.tab_mut().branch_list_state.select(Some(i));
                app.checkout_selected_branch();
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;
    use gitkraft_core::BranchInfo;

    fn branch(name: &str, kind: BranchType, head: bool) -> BranchInfo {
        BranchInfo {
            name: name.into(),
            branch_type: kind,
            is_head: head,
            target_oid: None,
            upstream_ahead: None,
            upstream_behind: None,
        }
    }

    fn app() -> App {
        let mut app = App::new();
        app.tab_mut().branches = vec![
            branch("main", BranchType::Local, true),
            branch("feature/login", BranchType::Local, false),
            branch("origin/main", BranchType::Remote, false),
        ];
        app
    }

    fn key(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    #[test]
    fn the_sheet_lists_local_branches_and_adds_remote_ones_when_expanded() {
        let mut app = app();
        open(&mut app);
        assert_eq!(rows(&app), [0, 1]);
        handle_key(&mut app, key(KeyCode::Tab));
        assert_eq!(rows(&app), [0, 1, 2]);
    }

    #[test]
    fn typing_filters_and_esc_closes() {
        let mut app = app();
        open(&mut app);
        for c in "LOG".chars() {
            handle_key(&mut app, key(KeyCode::Char(c)));
        }
        assert_eq!(rows(&app), [1]);
        handle_key(&mut app, key(KeyCode::Esc));
        assert!(!app.sheet_open);
    }

    #[test]
    fn the_sidebar_filter_hides_rows_but_keeps_real_indices() {
        let mut app = app();
        app.branch_filter = "main".into();
        assert_eq!(app.visible_branches(), [0, 2]);
        app.tab_mut().branch_list_state.select(Some(0));
        app.step_branch(1);
        assert_eq!(app.tab().branch_list_state.selected(), Some(2));
        app.step_branch(1);
        assert_eq!(app.tab().branch_list_state.selected(), Some(0));
    }
}
