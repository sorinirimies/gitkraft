use crossterm::event::{KeyCode, KeyEvent};

use crate::app::{App, InputMode, InputPurpose};

/// Handle keys when the Branches pane is active.
pub fn handle_key(app: &mut App, key: KeyEvent) {
    match key.code {
        // Navigation
        KeyCode::Char('j') => app.step_branch(1),
        KeyCode::Char('k') => app.step_branch(-1),

        // Checkout selected branch
        KeyCode::Enter => {
            app.checkout_selected_branch();
        }

        // Create new branch (enter input mode)
        KeyCode::Char('b') => {
            app.input_buffer.clear();
            app.input_mode = InputMode::Input;
            app.input_purpose = InputPurpose::BranchName;
            app.tab_mut().status_message = Some("Enter new branch name:".into());
        }

        // Delete selected branch
        KeyCode::Char('D') => {
            app.delete_selected_branch();
        }

        // Merge selected branch into HEAD
        KeyCode::Char('m') => {
            app.merge_selected_branch();
        }

        // Rebase HEAD onto selected branch
        KeyCode::Char('R') => {
            app.rebase_onto_selected_branch();
        }

        // Rename selected branch
        KeyCode::Char('e') => {
            app.rename_selected_branch();
        }

        // Delete a remote branch (push --delete)
        KeyCode::Char('X') => {
            app.delete_selected_remote_branch();
        }

        // Deselect
        KeyCode::Esc => {
            if app.branch_filter.is_empty() {
                app.tab_mut().branch_list_state.select(None);
            } else {
                app.branch_filter.clear();
            }
        }

        _ => {}
    }
}
