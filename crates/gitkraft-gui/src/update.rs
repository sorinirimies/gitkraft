//! Top-level update function for the GitKraft application.
//!
//! Matches on each [`Message`] variant and delegates to the appropriate
//! feature's update handler. Each feature handler receives `&mut GitKraft`
//! and the message, and returns a `Task<Message>` for any follow-up async work.

use std::collections::HashSet;

use iced::Task;

use crate::macros::StringErr;
use crate::message::Message;
use crate::state::GitKraft;

/// Brings the window back and to the front.
fn show_window() -> Task<Message> {
    iced::window::oldest().and_then(|id| {
        iced::window::set_mode(id, iced::window::Mode::Windowed)
            .chain(iced::window::minimize(id, false))
            .chain(iced::window::gain_focus(id))
    })
}

/// Hides the window; the app keeps running in the tray.
fn hide_window() -> Task<Message> {
    iced::window::oldest().and_then(|id| iced::window::set_mode(id, iced::window::Mode::Hidden))
}

impl GitKraft {
    /// Brings the hub up (and shows it unless `hidden`).
    fn open_hub(&mut self, hidden: bool) -> Task<Message> {
        if self.hub.is_some() {
            self.hub_hidden = hidden;
            return Task::none();
        }
        let tabs: Vec<(Option<std::path::PathBuf>, Vec<String>)> = self
            .tabs
            .iter()
            .map(|t| {
                (
                    t.repo_path.clone(),
                    t.remotes.iter().filter_map(|r| r.url.clone()).collect(),
                )
            })
            .collect();
        let (state, task) = crate::features::hub::HubState::open(tabs);
        self.hub = Some(Box::new(state));
        self.hub_hidden = hidden;
        task.map(Message::Hub)
    }

    /// What the tray menu shows now.
    #[must_use]
    pub fn tray_info(&self) -> crate::tray::TrayInfo {
        let agents = self.hub.as_ref().map(|h| &h.agents);
        crate::tray::TrayInfo {
            runs_schedule: agents.is_some_and(|a| a.runs_schedule()),
            hub_up: self.hub.is_some(),
            jobs: agents.map_or(0, |a| a.cfg.jobs.iter().filter(|j| j.enabled).count()),
            unseen: agents.map_or(0, |a| a.unseen()),
            autostart: self.autostart,
            close_to_tray: self.close_to_tray,
        }
    }

    fn refresh_tray(&mut self) -> Task<Message> {
        if !self.tray_icon {
            return Task::none();
        }
        let info = self.tray_info();
        if self.tray_on {
            crate::tray::update(&info);
            return Task::none();
        }
        self.tray_on = crate::tray::start(&info);
        if !self.tray_on && self.background {
            // Hidden with no tray to bring it back would strand the user.
            self.background = false;
            return show_window();
        }
        Task::none()
    }

    fn tray_command(&mut self, command: crate::tray::TrayCommand) -> Task<Message> {
        use crate::tray::TrayCommand as C;
        match command {
            C::Show => show_window(),
            C::ShowHub => Task::batch([self.open_hub(false), show_window()]),
            C::RunAgents => {
                let job = self
                    .hub
                    .as_ref()
                    .and_then(|h| h.agents.cfg.jobs.iter().find(|j| j.enabled))
                    .map(|j| j.name.clone());
                match job {
                    Some(name) => self.update(Message::Hub(
                        crate::features::hub::HubMessage::AgentRun(name),
                    )),
                    None => Task::none(),
                }
            }
            C::ToggleAutostart => {
                self.set_autostart(!self.autostart);
                self.refresh_tray()
            }
            C::ToggleCloseToTray => {
                self.close_to_tray = !self.close_to_tray;
                if !cfg!(test) {
                    let v = self.close_to_tray;
                    let _ = gitkraft_core::features::persistence::ops::update_settings(|s| {
                        s.close_to_tray = v;
                    });
                }
                self.refresh_tray()
            }
            C::Quit => iced::exit(),
        }
    }

    /// Turns the login entry on or off and remembers the choice.
    fn set_autostart(&mut self, on: bool) {
        if cfg!(test) {
            self.autostart = on;
            return;
        }
        let exe = gitkraft_core::features::autostart::gui_executable();
        match gitkraft_core::features::autostart::set_enabled(on, &exe) {
            Ok(()) => {
                self.autostart = on;
                let _ = gitkraft_core::features::persistence::ops::update_settings(|s| {
                    s.autostart = on;
                });
            }
            Err(e) => tracing::warn!("autostart: {e}"),
        }
    }

    /// The single entry-point for all application updates. Iced calls this
    /// whenever a [`Message`] is produced (by user interaction or an async
    /// task completing).
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match &message {
            // ── Hub ───────────────────────────────────────────────────────
            Message::Hub(crate::features::hub::HubMessage::Open) => self.open_hub(false),
            Message::Hub(crate::features::hub::HubMessage::Close) => {
                // With a tray the hub keeps running behind the main screen: its scheduler is
                // the one that runs the daily agent jobs.
                if self.tray_on {
                    self.hub_hidden = true;
                } else {
                    self.hub = None;
                }
                Task::none()
            }
            Message::BackgroundStart => self.open_hub(true),
            Message::TrayRefresh => self.refresh_tray(),
            Message::Tray(command) => self.tray_command(*command),
            Message::CloseRequested => {
                if self.tray_on && self.close_to_tray {
                    hide_window()
                } else {
                    iced::exit()
                }
            }
            Message::Hub(m) => match self.hub.as_mut() {
                Some(hub) => {
                    let task = hub.update(m.clone()).map(Message::Hub);
                    // a wiki page written for editing opens in the chosen editor
                    if let Some(path) = hub.take_draft_to_open()
                        && let Err(e) = self.editor.open_file_or_default(&path)
                    {
                        hub.notice =
                            Some((format!("could not open {}: {e}", path.display()), false));
                    }
                    task
                }
                None => Task::none(),
            },

            // ── Tabs ──────────────────────────────────────────────────────
            Message::SwitchTab(index) => {
                // Branch and stash filters belong to the repository on screen.
                self.branch_filter.clear();
                self.stash_filter.clear();
                self.branch_sheet_open = false;
                let index = *index;
                if index < self.tabs.len() {
                    self.active_tab = index;
                }
                Task::none()
            }

            Message::NewTab => {
                self.tabs.push(crate::state::RepoTab::new_empty());
                self.active_tab = self.tabs.len() - 1;
                // Refresh recent repos so the welcome screen is up to date.
                crate::features::repo::commands::load_recent_repos_async()
            }

            Message::CloseTab(index) => {
                let index = *index;
                if self.tabs.len() > 1 && index < self.tabs.len() {
                    self.tabs.remove(index);
                    // Adjust active_tab if needed.
                    if self.active_tab >= self.tabs.len() {
                        self.active_tab = self.tabs.len() - 1;
                    } else if self.active_tab > index {
                        self.active_tab -= 1;
                    }
                }
                let (open_tabs, active) = self.session_state();
                Task::batch([
                    crate::features::repo::commands::save_session_async(open_tabs, active),
                    crate::features::repo::commands::save_layout_async(self.current_layout()),
                ])
            }

            // ── Repository ────────────────────────────────────────────────
            Message::OpenRepo
            | Message::InitRepo
            | Message::RepoSelected(_)
            | Message::RepoInitSelected(_)
            | Message::CloneSpecChanged(_)
            | Message::CloneRepo
            | Message::CloneDestSelected(_)
            | Message::Cloned(_)
            | Message::RepoOpened(_)
            | Message::RefreshRepo
            | Message::RepoRefreshed(_)
            | Message::OpenRecentRepo(_)
            | Message::CloseRepo
            | Message::RepoRecorded(_)
            | Message::RepoRestoredAt(_, _)
            | Message::MoreCommitsLoaded(_)
            | Message::SettingsLoaded(_)
            | Message::GitOperationResult(_) => {
                crate::features::repo::update::update(self, message)
            }

            // ── Branches ──────────────────────────────────────────────────
            Message::CheckoutBranch(_)
            | Message::BranchCheckedOut(_)
            | Message::CreateBranch
            | Message::NewBranchNameChanged(_)
            | Message::BranchCreated(_)
            | Message::DeleteBranch(_)
            | Message::BranchDeleted(_)
            | Message::ToggleBranchCreate
            | Message::ToggleLocalBranches
            | Message::ToggleRemoteBranches => {
                crate::features::branches::update::update(self, message)
            }

            // ── Commits ───────────────────────────────────────────────────
            Message::SelectCommit(_)
            | Message::CommitFileListLoaded(_)
            | Message::SingleFileDiffLoaded(_)
            | Message::DiffFileWithWorkingTree(_, _)
            | Message::DiffWithWorkingTreeLoaded(_)
            | Message::DiffMultiWithWorkingTree(_, _)
            | Message::CheckoutFileAtCommit(_, _)
            | Message::CheckoutMultiFilesAtCommit(_, _)
            | Message::CommitRangeDiffLoaded(_) => {
                // Both the commits and diff features care about SelectCommit.
                // We delegate to the commits handler which also loads the diff.
                crate::features::commits::update::update(self, message)
            }

            Message::CommitMessageChanged(_)
            | Message::CreateCommit
            | Message::DraftCommitMessage
            | Message::AiAgentPicked(_)
            | Message::AiGetKey
            | Message::AiDiscover
            | Message::AiDiscovered(_)
            | Message::AiSignIn
            | Message::AiDeviceCode(_)
            | Message::AiSignedIn(_)
            | Message::AiModelPicked(..)
            | Message::AiModelInput(_)
            | Message::AiDefaultModel(_)
            | Message::AiKeyInput(_)
            | Message::AiSaveKey
            | Message::CommitDrafted(_)
            | Message::CommitCreated(_) => crate::features::commits::update::update(self, message),

            Message::CommitLogScrolled(abs_y, rel_y) => {
                // Store the scroll offset so the view can virtualise rows.
                self.active_tab_mut().commit_scroll_offset = *abs_y;

                // Pagination: load more commits when the user nears the bottom.
                const COMMITS_PAGE_SIZE: usize = 200;
                const LOAD_TRIGGER_RELATIVE: f32 = 0.85;

                let tab = self.active_tab();
                if *rel_y >= LOAD_TRIGGER_RELATIVE
                    && tab.has_more_commits
                    && !tab.is_loading_more_commits
                    && let Some(path) = tab.repo_path.clone()
                {
                    let current = tab.commits.len();
                    self.active_tab_mut().is_loading_more_commits = true;
                    return crate::features::repo::commands::load_more_commits(
                        path,
                        current,
                        COMMITS_PAGE_SIZE,
                    );
                }
                Task::none()
            }

            Message::DiffViewScrolled(abs_y) => {
                self.active_tab_mut().diff_scroll_offset = *abs_y;
                Task::none()
            }

            // ── Staging ───────────────────────────────────────────────────
            Message::StageFile(_)
            | Message::UnstageFile(_)
            | Message::StageAll
            | Message::UnstageAll
            | Message::DiscardFile(_)
            | Message::ConfirmDiscard(_)
            | Message::CancelDiscard
            | Message::StagingUpdated(_)
            | Message::ToggleSelectUnstaged(_)
            | Message::ToggleSelectStaged(_)
            | Message::StageSelected
            | Message::UnstageSelected
            | Message::DiscardSelected
            | Message::DiscardStagedFile(_) => {
                crate::features::staging::update::update(self, message)
            }

            // ── Stash ───────────────────────────────────────────────
            Message::StashSave
            | Message::StashPop(_)
            | Message::StashPopFirst
            | Message::StashDrop(_)
            | Message::StashUpdated(_)
            | Message::StashMessageChanged(_)
            | Message::StashApply(_)
            | Message::ViewStashDiff(_)
            | Message::StashDiffLoaded(_) => crate::features::stash::update::update(self, message),

            // ── Remotes ───────────────────────────────────────────────────
            Message::Fetch | Message::FetchCompleted(_) => {
                crate::features::remotes::update::update(self, message)
            }

            // ── UI / misc ─────────────────────────────────────────────────
            Message::LoadStagingFileDiff(_, _)
            | Message::StagingFileDiffLoaded(_)
            | Message::SelectDiffByIndex(_)
            | Message::CommitMultiDiffLoaded(_) => {
                crate::features::diff::update::update(self, message)
            }

            Message::ModifiersChanged(mods) => {
                self.keyboard_modifiers = *mods;
                Task::none()
            }

            Message::DismissError => {
                self.active_tab_mut().error_message = None;
                Task::none()
            }

            Message::ZoomIn => {
                self.ui_scale = ((self.ui_scale + 0.1) * 10.0).round() / 10.0;
                self.ui_scale = self.ui_scale.min(2.0);
                crate::features::repo::commands::save_layout_async(self.current_layout())
            }

            Message::ZoomOut => {
                self.ui_scale = ((self.ui_scale - 0.1) * 10.0).round() / 10.0;
                self.ui_scale = self.ui_scale.max(0.5);
                crate::features::repo::commands::save_layout_async(self.current_layout())
            }

            Message::ZoomReset => {
                self.ui_scale = 1.0;
                crate::features::repo::commands::save_layout_async(self.current_layout())
            }

            Message::AnimationTick => {
                self.animation_tick = self.animation_tick.wrapping_add(1);
                Task::none()
            }

            Message::ShiftArrowDown => {
                // Priority 1: file list (if commit files are loaded and a file is selected).
                let file_info: Option<(usize, usize)> = {
                    let tab = self.active_tab();
                    if !tab.commit_files.is_empty() {
                        tab.selected_file_index
                            .map(|cur| (cur, tab.commit_files.len()))
                    } else {
                        None
                    }
                };
                if let Some((current, files_len)) = file_info {
                    let new_idx = (current + 1).min(files_len.saturating_sub(1));
                    if new_idx != current {
                        return crate::features::diff::update::update(
                            self,
                            Message::SelectDiffByIndex(new_idx),
                        );
                    }
                    return Task::none();
                }
                // Priority 2: commit log.
                let commit_info: Option<(usize, usize)> = {
                    let tab = self.active_tab();
                    if !tab.commits.is_empty() {
                        Some((tab.selected_commit.unwrap_or(0), tab.commits.len()))
                    } else {
                        None
                    }
                };
                if let Some((current, commits_len)) = commit_info {
                    let new_idx = (current + 1).min(commits_len.saturating_sub(1));
                    if new_idx != current {
                        return crate::features::commits::update::update(
                            self,
                            Message::SelectCommit(new_idx),
                        );
                    }
                }
                Task::none()
            }

            Message::ShiftArrowUp => {
                // Priority 1: file list (if commit files are loaded and a file is selected).
                let file_info: Option<(usize, usize)> = {
                    let tab = self.active_tab();
                    if !tab.commit_files.is_empty() {
                        tab.selected_file_index
                            .map(|cur| (cur, tab.commit_files.len()))
                    } else {
                        None
                    }
                };
                if let Some((current, _files_len)) = file_info {
                    let new_idx = current.saturating_sub(1);
                    if new_idx != current {
                        return crate::features::diff::update::update(
                            self,
                            Message::SelectDiffByIndex(new_idx),
                        );
                    }
                    return Task::none();
                }
                // Priority 2: commit log.
                let commit_info: Option<(usize, usize)> = {
                    let tab = self.active_tab();
                    if !tab.commits.is_empty() {
                        Some((tab.selected_commit.unwrap_or(0), tab.commits.len()))
                    } else {
                        None
                    }
                };
                if let Some((current, _commits_len)) = commit_info {
                    let new_idx = current.saturating_sub(1);
                    if new_idx != current {
                        return crate::features::commits::update::update(
                            self,
                            Message::SelectCommit(new_idx),
                        );
                    }
                }
                Task::none()
            }

            Message::JumpToFirstCommit => {
                let tab = self.active_tab_mut();
                if !tab.commits.is_empty() {
                    tab.selected_commit = Some(0);
                    tab.anchor_commit_index = Some(0);
                    tab.selected_commits.clear();
                }
                iced::widget::operation::scroll_to(
                    crate::features::commits::view::commit_log_scroll_id(self.active_tab),
                    iced::widget::operation::AbsoluteOffset { x: 0.0, y: 0.0 },
                )
            }

            Message::JumpToLastCommit => {
                let last = self.active_tab().commits.len().saturating_sub(1);
                if !self.active_tab().commits.is_empty() {
                    let tab = self.active_tab_mut();
                    tab.selected_commit = Some(last);
                    tab.anchor_commit_index = Some(last);
                    tab.selected_commits.clear();
                }
                iced::widget::operation::scroll_to(
                    crate::features::commits::view::commit_log_scroll_id(self.active_tab),
                    iced::widget::operation::AbsoluteOffset {
                        x: 0.0,
                        y: f32::MAX,
                    },
                )
            }

            Message::ToggleCommitSelection => {
                let index = match self.active_tab().selected_commit {
                    Some(i) => i,
                    None => return Task::none(),
                };
                let tab = self.active_tab_mut();
                if tab.selected_commits.contains(&index) {
                    tab.selected_commits.retain(|&i| i != index);
                } else {
                    tab.selected_commits.push(index);
                    tab.selected_commits.sort_unstable();
                }
                Task::none()
            }

            Message::ToggleSidebar => {
                self.sidebar_expanded = !self.sidebar_expanded;
                crate::features::repo::commands::save_layout_async(self.current_layout())
            }

            Message::WindowResized(w, h) => {
                let w = *w;
                let h = *h;
                self.window_width = w;
                self.window_height = h;
                Task::none()
            }

            Message::WindowMoved(x, y) => {
                let x = *x;
                let y = *y;
                self.window_x = x;
                self.window_y = y;
                Task::none()
            }

            Message::ToggleAbout => {
                self.show_about = !self.show_about;
                Task::none()
            }

            Message::OpenUrl(url) => {
                if let Err(e) = gitkraft_core::open_file_default(std::path::Path::new(url)) {
                    self.active_tab_mut().error_message =
                        Some(format!("Could not open {url}: {e}"));
                }
                Task::none()
            }

            Message::OpenSettingsFile => {
                // Resolve the settings file path.
                let path = match gitkraft_core::features::persistence::ops::settings_json_path() {
                    Ok(p) => p,
                    Err(e) => {
                        let msg = format!("Cannot determine settings path: {e}");
                        self.active_tab_mut().error_message = Some(msg);
                        return Task::none();
                    }
                };

                // Ensure the file exists so the editor can open it immediately.
                if !path.exists() {
                    let snap = gitkraft_core::features::persistence::ops::load_settings()
                        .unwrap_or_default();
                    if let Err(e) = gitkraft_core::features::persistence::ops::save_settings(&snap)
                    {
                        let msg = format!("Could not create settings file: {e}");
                        self.active_tab_mut().error_message = Some(msg);
                        return Task::none();
                    }
                }

                let path_str = path.display().to_string();

                // open_file_or_default tries the configured editor first, then
                // falls back to the system default opener (xdg-open / open /
                // start).  On macOS, GUI editors are activated via `open -a`
                // so the existing window is brought to the front.
                match self.editor.open_file_or_default(&path) {
                    Ok(method) => {
                        let msg = format!("Settings opened in {method} — {path_str}");
                        self.active_tab_mut().status_message = Some(msg);
                    }
                    Err(e) => {
                        // Opening failed entirely — show the path so the user
                        // can find and open the file manually.
                        let msg = format!("Could not open settings ({e}) — file is at: {path_str}");
                        self.active_tab_mut().error_message = Some(msg);
                    }
                }
                Task::none()
            }

            // ── Pane resize ───────────────────────────────────────────────
            Message::PaneDragStart(target, _x) => {
                self.dragging = Some(*target);
                // Position is 0.0 because `on_press` doesn't provide coords.
                // We set drag_initialized to false so the first `PaneDragMove`
                // captures the real position instead of computing a bogus delta.
                self.drag_initialized = false;
                Task::none()
            }

            Message::PaneDragStartH(target, _y) => {
                self.dragging_h = Some(*target);
                self.drag_initialized_h = false;
                Task::none()
            }

            Message::PaneDragMove(x, y) => {
                use crate::state::{DragTarget, DragTargetH};

                // Always record cursor position so context menus open at the pointer.
                self.cursor_pos = iced::Point::new(*x, *y);

                if let Some(target) = self.dragging {
                    if !self.drag_initialized {
                        // First move after press — just record the position.
                        self.drag_start_x = *x;
                        self.drag_initialized = true;
                    } else {
                        let dx = *x - self.drag_start_x;
                        self.drag_start_x = *x;

                        // Drag from the rendered (clamped) size so the divider
                        // tracks the cursor in small windows.
                        let d = self.layout();
                        let (orig_sidebar, orig_commit) =
                            (self.sidebar_width, self.commit_log_width);
                        self.sidebar_width = d.sidebar_width.max(1.0);
                        self.commit_log_width = d.commit_log_width.max(1.0);
                        let cols = crate::layout::CommitColumns::compute(
                            d.commit_log_width,
                            self.commit_ref_width,
                            self.commit_graph_width,
                        );
                        let (orig_ref, orig_graph, orig_difflist) = (
                            self.commit_ref_width,
                            self.commit_graph_width,
                            self.diff_file_list_width,
                        );
                        self.commit_ref_width = cols.ref_w.max(1.0);
                        self.commit_graph_width = cols.graph_w.max(1.0);
                        self.diff_file_list_width = d.diff_file_list_width.max(1.0);

                        let dragged = target;
                        match target {
                            DragTarget::SidebarRight => {
                                self.sidebar_width = (self.sidebar_width + dx).clamp(120.0, 500.0);
                            }
                            DragTarget::CommitLogRight => {
                                self.commit_log_width =
                                    (self.commit_log_width + dx).clamp(200.0, 1200.0);
                            }
                            DragTarget::DiffFileListRight => {
                                self.diff_file_list_width =
                                    (self.diff_file_list_width + dx).clamp(100.0, 400.0);
                            }
                            DragTarget::StagingUnstagedRight => {
                                let staging_w = self.window_width;
                                if staging_w > 0.0 {
                                    let ratio_delta = dx / staging_w;
                                    self.staging_unstaged_ratio = (self.staging_unstaged_ratio
                                        + ratio_delta)
                                        .clamp(0.15, 0.7);
                                    let max_staged =
                                        (1.0 - self.staging_unstaged_ratio - 0.1).max(0.1);
                                    if self.staging_staged_ratio > max_staged {
                                        self.staging_staged_ratio = max_staged;
                                    }
                                }
                            }
                            DragTarget::StagingStagedRight => {
                                let staging_w = self.window_width;
                                if staging_w > 0.0 {
                                    let ratio_delta = dx / staging_w;
                                    let max_staged =
                                        (1.0 - self.staging_unstaged_ratio - 0.1).max(0.1);
                                    self.staging_staged_ratio = (self.staging_staged_ratio
                                        + ratio_delta)
                                        .clamp(0.1, max_staged);
                                }
                            }
                            DragTarget::CommitRefColumnRight => {
                                self.commit_ref_width =
                                    (self.commit_ref_width + dx).clamp(60.0, 250.0);
                            }
                            DragTarget::CommitGraphColumnRight => {
                                self.commit_graph_width =
                                    (self.commit_graph_width + dx).clamp(24.0, 300.0);
                            }
                        }
                        // Only the dragged divider keeps its new value; others
                        // retain their saved (unclamped) sizes.
                        if dragged != DragTarget::SidebarRight {
                            self.sidebar_width = orig_sidebar;
                        }
                        if dragged != DragTarget::CommitLogRight {
                            self.commit_log_width = orig_commit;
                        }
                        if dragged != DragTarget::CommitRefColumnRight {
                            self.commit_ref_width = orig_ref;
                        }
                        if dragged != DragTarget::CommitGraphColumnRight {
                            self.commit_graph_width = orig_graph;
                        }
                        if dragged != DragTarget::DiffFileListRight {
                            self.diff_file_list_width = orig_difflist;
                        }
                    }
                }

                if let Some(target_h) = self.dragging_h {
                    if !self.drag_initialized_h {
                        self.drag_start_y = *y;
                        self.drag_initialized_h = true;
                    } else {
                        let dy = *y - self.drag_start_y;
                        self.drag_start_y = *y;

                        match target_h {
                            DragTargetH::StagingTop => {
                                // Dragging up → larger staging area (subtract dy).
                                self.staging_height =
                                    (self.staging_height - dy).clamp(100.0, 600.0);
                            }
                            DragTargetH::SidebarBranchesBottom => {
                                // Convert pixel delta to ratio delta based on
                                // the approximate sidebar height.
                                let sidebar_h = self.window_height - 120.0;
                                if sidebar_h > 0.0 {
                                    let ratio_delta = dy / sidebar_h;
                                    self.sidebar_branches_ratio =
                                        (self.sidebar_branches_ratio + ratio_delta).clamp(0.1, 0.8);
                                    // Ensure stash doesn't get squeezed out.
                                    let max_stash =
                                        (1.0 - self.sidebar_branches_ratio - 0.05).max(0.05);
                                    if self.sidebar_stash_ratio > max_stash {
                                        self.sidebar_stash_ratio = max_stash;
                                    }
                                }
                            }
                            DragTargetH::SidebarStashBottom => {
                                let sidebar_h = self.window_height - 120.0;
                                if sidebar_h > 0.0 {
                                    let ratio_delta = dy / sidebar_h;
                                    let max_stash =
                                        (1.0 - self.sidebar_branches_ratio - 0.05).max(0.05);
                                    self.sidebar_stash_ratio = (self.sidebar_stash_ratio
                                        + ratio_delta)
                                        .clamp(0.05, max_stash);
                                }
                            }
                        }
                    }
                }

                Task::none()
            }

            Message::PaneDragEnd => {
                self.dragging = None;
                self.dragging_h = None;
                self.drag_initialized = false;
                self.drag_initialized_h = false;
                crate::features::repo::commands::save_layout_async(self.current_layout())
            }

            // ── Context menu lifecycle ────────────────────────────────────────────────
            Message::OpenBranchContextMenu(name, local_index, is_current) => {
                self.open_context_menu(crate::state::ContextMenu::Branch {
                    name: name.clone(),
                    is_current: *is_current,
                    local_index: *local_index,
                });
                Task::none()
            }

            Message::OpenRemoteBranchContextMenu(name) => {
                self.open_context_menu(crate::state::ContextMenu::RemoteBranch {
                    name: name.clone(),
                });
                Task::none()
            }

            Message::OpenCommitFileContextMenu(oid, file_path) => {
                self.open_context_menu(crate::state::ContextMenu::CommitFile {
                    oid: oid.clone(),
                    file_path: file_path.clone(),
                });
                Task::none()
            }

            Message::OpenStashContextMenu(index) => {
                let index = *index;
                self.open_context_menu(crate::state::ContextMenu::Stash { index });
                Task::none()
            }

            Message::OpenUnstagedFileContextMenu(path) => {
                self.open_context_menu(crate::state::ContextMenu::UnstagedFile {
                    path: path.clone(),
                });
                Task::none()
            }

            Message::OpenStagedFileContextMenu(path) => {
                self.open_context_menu(crate::state::ContextMenu::StagedFile {
                    path: path.clone(),
                });
                Task::none()
            }

            Message::OpenCommitContextMenu(idx) => {
                let oid = self.active_tab().commits.get(*idx).map(|c| c.oid.clone());
                if let Some(oid) = oid {
                    self.open_context_menu(crate::state::ContextMenu::Commit { index: *idx, oid });
                }
                Task::none()
            }

            Message::OpenSearchResultContextMenu(idx) => {
                if let Some(commit) = self.search_results.get(*idx) {
                    let oid = commit.oid.clone();
                    self.open_context_menu(crate::state::ContextMenu::Commit { index: *idx, oid });
                }
                Task::none()
            }

            Message::CloseContextMenu => {
                self.dismiss_menu();
                Task::none()
            }

            // ── Inline branch rename ──────────────────────────────────────────────────
            Message::BeginRenameBranch(name) => {
                let tab = self.active_tab_mut();
                tab.context_menu = None;
                tab.rename_branch_input = name.clone();
                tab.rename_branch_target = Some(name.clone());
                Task::none()
            }

            Message::RenameBranchInputChanged(s) => {
                self.active_tab_mut().rename_branch_input = s.clone();
                Task::none()
            }

            Message::CancelRename => {
                let tab = self.active_tab_mut();
                tab.rename_branch_target = None;
                tab.rename_branch_input.clear();
                Task::none()
            }

            Message::ConfirmRenameBranch => {
                let (original, new_name, path) = {
                    let tab = self.active_tab();
                    (
                        tab.rename_branch_target.clone(),
                        tab.rename_branch_input.trim().to_string(),
                        tab.repo_path.clone(),
                    )
                };
                if let (Some(orig), false) = (&original, new_name.is_empty())
                    && *orig != new_name
                    && let Some(path) = path
                {
                    let orig = orig.clone();
                    {
                        let tab = self.active_tab_mut();
                        tab.rename_branch_target = None;
                        tab.rename_branch_input.clear();
                        tab.is_loading = true;
                        tab.status_message = Some(format!("Renaming '{orig}' → '{new_name}'…"));
                    }
                    return crate::features::repo::commands::rename_branch_async(
                        path, orig, new_name,
                    );
                }
                self.active_tab_mut().rename_branch_target = None;
                Task::none()
            }

            // ── Branch context menu actions ───────────────────────────────────────────────
            Message::PushBranch(name) => {
                let name = name.clone();
                let remote = self.active_tab().default_remote();
                self.dismiss_menu();
                with_repo!(
                    self,
                    loading,
                    format!("Pushing '{name}' to {remote}…"),
                    |path| crate::features::repo::commands::push_branch_async(path, name, remote)
                )
            }

            Message::ForcePushBranch => {
                let branch = self.active_tab().current_branch.clone().unwrap_or_default();
                let remote = self.active_tab().default_remote();
                with_repo!(
                    self,
                    loading,
                    format!("Force pushing '{branch}' to {remote}…"),
                    |path| crate::features::repo::commands::force_push_branch_async(
                        path, branch, remote
                    )
                )
            }

            Message::PullBranch(_name) => {
                let remote = self.active_tab().default_remote();
                self.dismiss_menu();
                with_repo!(
                    self,
                    loading,
                    format!("Pulling from {remote} (rebase)…"),
                    |path| crate::features::repo::commands::pull_rebase_async(path, remote)
                )
            }

            Message::RebaseOnto(target) => {
                let target = target.clone();
                self.dismiss_menu();
                with_repo!(
                    self,
                    loading,
                    format!("Rebasing onto '{target}'…"),
                    |path| crate::features::repo::commands::rebase_onto_async(path, target)
                )
            }

            Message::MergeBranch(name) => {
                let name = name.clone();
                self.dismiss_menu();
                with_repo!(
                    self,
                    loading,
                    format!("Merging '{name}' into current branch…"),
                    |path| crate::features::repo::commands::merge_branch_async(path, name)
                )
            }

            Message::CheckoutRemoteBranch(name) => {
                let name = name.clone();
                self.dismiss_menu();
                with_repo!(self, loading, format!("Checking out '{name}'…"), |path| {
                    crate::features::repo::commands::checkout_remote_branch_async(path, name)
                })
            }

            Message::DeleteRemoteBranch(name) => {
                let name = name.clone();
                self.dismiss_menu();
                with_repo!(
                    self,
                    loading,
                    format!("Deleting remote branch '{name}'…"),
                    |path| crate::features::repo::commands::delete_remote_branch_async(path, name)
                )
            }

            Message::BeginCreateTag(oid, annotated) => {
                let tab = self.active_tab_mut();
                tab.context_menu = None;
                tab.create_tag_target_oid = Some(oid.clone());
                tab.create_tag_annotated = *annotated;
                tab.create_tag_name.clear();
                tab.create_tag_message.clear();
                Task::none()
            }

            Message::TagNameChanged(s) => {
                self.active_tab_mut().create_tag_name = s.clone();
                Task::none()
            }

            Message::TagMessageChanged(s) => {
                self.active_tab_mut().create_tag_message = s.clone();
                Task::none()
            }

            Message::ConfirmCreateTag => {
                let (oid, name, message, annotated, path) = {
                    let tab = self.active_tab();
                    (
                        tab.create_tag_target_oid.clone(),
                        tab.create_tag_name.trim().to_string(),
                        tab.create_tag_message.trim().to_string(),
                        tab.create_tag_annotated,
                        tab.repo_path.clone(),
                    )
                };
                if let (Some(oid), false) = (&oid, name.is_empty())
                    && let Some(path) = path
                {
                    let oid = oid.clone();
                    {
                        let tab = self.active_tab_mut();
                        tab.create_tag_target_oid = None;
                        tab.create_tag_name.clear();
                        tab.create_tag_message.clear();
                        tab.is_loading = true;
                        tab.status_message = Some(format!("Creating tag '{name}'…"));
                    }
                    return if annotated {
                        crate::features::repo::commands::create_annotated_tag_async(
                            path, name, message, oid,
                        )
                    } else {
                        crate::features::repo::commands::create_tag_async(path, name, oid)
                    };
                }
                Task::none()
            }

            Message::CancelCreateTag => {
                let tab = self.active_tab_mut();
                tab.create_tag_target_oid = None;
                tab.create_tag_name.clear();
                tab.create_tag_message.clear();
                Task::none()
            }

            Message::CherryPickCommit(oid) => {
                let oid = oid.clone();
                let short = gitkraft_core::utils::short_oid_str(&oid).to_string();
                self.dismiss_menu();
                with_repo!(self, loading, format!("Cherry-picking {short}…"), |path| {
                    crate::features::repo::commands::cherry_pick_async(path, oid)
                })
            }

            Message::BeginCreateBranchAtCommit(oid) => {
                let tab = self.active_tab_mut();
                tab.context_menu = None;
                tab.create_branch_at_oid = Some(oid.clone());
                tab.new_branch_name.clear();
                Task::none()
            }

            Message::ConfirmCreateBranchAtCommit => {
                let (oid, name, path) = {
                    let tab = self.active_tab();
                    (
                        tab.create_branch_at_oid.clone(),
                        tab.new_branch_name.trim().to_string(),
                        tab.repo_path.clone(),
                    )
                };
                if let (Some(oid), false) = (&oid, name.is_empty())
                    && let Some(path) = path
                {
                    let oid = oid.clone();
                    {
                        let tab = self.active_tab_mut();
                        tab.create_branch_at_oid = None;
                        tab.new_branch_name.clear();
                        tab.is_loading = true;
                        tab.status_message = Some(format!("Creating branch '{name}'…"));
                    }
                    return crate::features::repo::commands::create_branch_at_commit_async(
                        path, name, oid,
                    );
                }
                Task::none()
            }

            Message::CancelCreateBranchAtCommit => {
                let tab = self.active_tab_mut();
                tab.create_branch_at_oid = None;
                tab.new_branch_name.clear();
                Task::none()
            }

            // ── Commit context menu actions ───────────────────────────────────────
            Message::ExecuteCommitAction(oid, action) => {
                let oid = oid.clone();
                let action = action.clone();
                let label = action.label();
                self.dismiss_menu();
                with_repo!(self, loading, format!("{label}…"), |path| {
                    crate::features::repo::commands::execute_commit_action_async(path, oid, action)
                })
            }

            Message::CheckoutCommitDetached(oid) => {
                let oid = oid.clone();
                let short = gitkraft_core::utils::short_oid_str(&oid).to_string();
                self.dismiss_menu();
                with_repo!(self, loading, format!("Checking out {short}…"), |path| {
                    crate::features::repo::commands::checkout_commit_async(path, oid)
                })
            }

            Message::RebaseOntoCommit(oid) => {
                let oid = oid.clone();
                let short = gitkraft_core::utils::short_oid_str(&oid).to_string();
                with_repo!(
                    self,
                    dismiss,
                    loading,
                    format!("Rebasing onto {short}…"),
                    |path| crate::features::repo::commands::rebase_onto_async(path, oid)
                )
            }

            Message::RevertCommit(oid) => {
                let oid = oid.clone();
                let short = gitkraft_core::utils::short_oid_str(&oid).to_string();
                with_repo!(
                    self,
                    dismiss,
                    loading,
                    format!("Reverting {short}…"),
                    |path| crate::features::repo::commands::revert_commit_async(path, oid)
                )
            }

            Message::ResetSoft(oid) | Message::ResetMixed(oid) | Message::ResetHard(oid) => {
                let mode = match &message {
                    Message::ResetSoft(_) => gitkraft_core::ResetMode::Soft,
                    Message::ResetMixed(_) => gitkraft_core::ResetMode::Mixed,
                    Message::ResetHard(_) => gitkraft_core::ResetMode::Hard,
                    _ => unreachable!(),
                };
                let oid = oid.clone();
                let short = gitkraft_core::utils::short_oid_str(&oid).to_string();
                with_repo!(
                    self,
                    dismiss,
                    loading,
                    format!("Resetting ({mode}) to {short}…"),
                    |path| crate::features::repo::commands::reset_to_commit_async(path, oid, mode)
                )
            }

            // ── Shared ───────────────────────────────────────────────────────────────
            Message::CopyText(text) => {
                self.active_tab_mut().context_menu = None;
                iced::clipboard::write(text.clone())
            }

            // ── Persistence / misc ────────────────────────────────────────
            Message::ThemeChanged(index) => {
                if !self.apply_theme_choice(*index) {
                    return Task::none();
                }
                // Persist the selected theme name on a background thread.
                crate::features::repo::commands::save_theme_async(
                    self.persisted_theme_name().to_string(),
                )
            }

            Message::SystemThemeTick => {
                self.refresh_system_theme();
                Task::none()
            }

            Message::ThemeSaved(_)
            | Message::EditorSaved(_)
            | Message::LayoutSaved(_)
            | Message::SessionSaved(_) => Task::none(),

            Message::EditorChanged(editor) => {
                self.editor = editor.clone();
                self.active_tab_mut().status_message =
                    Some(format!("Editor set to {}", self.editor));
                // Persist the editor choice
                let name = self.editor.display_name().to_string();
                crate::features::repo::commands::save_editor_async(name)
            }

            Message::LayoutLoaded(result) => {
                if let Ok(Some(layout)) = result {
                    if let Some(w) = layout.sidebar_width {
                        self.sidebar_width = w;
                    }
                    if let Some(w) = layout.commit_log_width {
                        self.commit_log_width = w;
                    }
                    if let Some(h) = layout.staging_height {
                        self.staging_height = h;
                    }
                    if let Some(w) = layout.diff_file_list_width {
                        self.diff_file_list_width = w;
                    }
                    if let Some(expanded) = layout.sidebar_expanded {
                        self.sidebar_expanded = expanded;
                    }
                    if let Some(scale) = layout.ui_scale {
                        self.ui_scale = (scale * 10.0).round() / 10.0;
                        self.ui_scale = self.ui_scale.clamp(0.5, 2.0);
                    }
                }
                Task::none()
            }

            // ── Search ────────────────────────────────────────────────────
            Message::ToggleSearch => {
                self.search_visible = !self.search_visible;
                if !self.search_visible {
                    self.search_query = String::new();
                    self.search_results = Vec::new();
                    self.search_selected = None;
                    self.search_diff_files = Vec::new();
                    self.search_diff_selected = HashSet::new();
                    self.search_diff_content = Vec::new();
                    self.search_diff_oid = None;
                    Task::none()
                } else {
                    iced::widget::operation::focus_next()
                }
            }

            Message::SearchQueryChanged(query) => {
                let query = query.clone();
                self.search_query = query.clone();
                if query.trim().len() >= 2 {
                    if let Some(path) = self.active_tab().repo_path.clone() {
                        return crate::features::commits::commands::search_commits(path, query);
                    }
                } else {
                    self.search_results.clear();
                    self.search_selected = None;
                }
                Task::none()
            }

            Message::SearchResultsLoaded(result) => {
                match result {
                    Ok(results) => {
                        self.search_results = results.clone();
                        self.search_selected = if self.search_results.is_empty() {
                            None
                        } else {
                            Some(0)
                        };
                    }
                    Err(e) => {
                        self.search_results.clear();
                        self.active_tab_mut().error_message = Some(format!("Search failed: {e}"));
                    }
                }
                Task::none()
            }

            Message::SelectSearchResult(index) => {
                let index = *index;
                if index < self.search_results.len() {
                    self.search_selected = Some(index);
                }
                Task::none()
            }

            Message::ConfirmSearchResult => {
                if let Some(idx) = self.search_selected
                    && let Some(commit) = self.search_results.get(idx).cloned()
                {
                    let oid = commit.oid.clone();
                    // Keep search open — load the file list for commit vs working tree
                    self.search_diff_oid = Some(oid.clone());
                    self.search_diff_files.clear();
                    self.search_diff_selected.clear();
                    self.search_diff_content.clear();

                    if let Some(path) = self.active_tab().repo_path.clone() {
                        return crate::features::commits::commands::search_diff_file_list(
                            path, oid,
                        );
                    }
                }
                Task::none()
            }

            Message::SearchDiffFilesLoaded(result) => {
                match result {
                    Ok(files) => {
                        self.search_diff_files = files.clone();
                        self.search_diff_selected.clear();
                        self.search_diff_content.clear();
                    }
                    Err(e) => {
                        self.active_tab_mut().error_message =
                            Some(format!("Failed to load diff files: {e}"));
                    }
                }
                Task::none()
            }

            Message::ToggleSearchDiffFile(index) => {
                let index = *index;
                if self.search_diff_selected.contains(&index) {
                    self.search_diff_selected.remove(&index);
                } else {
                    self.search_diff_selected.insert(index);
                }
                Task::none()
            }

            Message::ToggleSearchDiffSelectAll => {
                if self.search_diff_selected.len() == self.search_diff_files.len() {
                    self.search_diff_selected.clear();
                } else {
                    self.search_diff_selected = (0..self.search_diff_files.len()).collect();
                }
                Task::none()
            }

            Message::ViewSearchDiffFile(index) => {
                let index = *index;
                if let Some(file) = self.search_diff_files.get(index) {
                    let file_path = file.display_path().to_string();
                    if let (Some(oid), Some(repo_path)) = (
                        self.search_diff_oid.clone(),
                        self.active_tab().repo_path.clone(),
                    ) {
                        return crate::features::commits::commands::search_diff_file(
                            repo_path, oid, file_path,
                        );
                    }
                }
                Task::none()
            }

            Message::SearchFileDiffLoaded(result) => {
                match result {
                    Ok(diff) => {
                        self.search_diff_content = vec![diff.clone()];
                    }
                    Err(e) => {
                        self.active_tab_mut().error_message =
                            Some(format!("Failed to load file diff: {e}"));
                    }
                }
                Task::none()
            }

            Message::DiffSelectedFiles => {
                if self.search_diff_selected.is_empty() {
                    return Task::none();
                }
                let file_paths: Vec<String> = self
                    .search_diff_selected
                    .iter()
                    .filter_map(|&i| self.search_diff_files.get(i))
                    .map(|f| f.display_path().to_string())
                    .collect();
                if let (Some(oid), Some(repo_path)) = (
                    self.search_diff_oid.clone(),
                    self.active_tab().repo_path.clone(),
                ) {
                    return crate::features::commits::commands::search_diff_multi_files(
                        repo_path, oid, file_paths,
                    );
                }
                Task::none()
            }

            Message::SearchMultiDiffLoaded(result) => {
                match result {
                    Ok(diffs) => {
                        self.search_diff_content = diffs.clone();
                    }
                    Err(e) => {
                        self.active_tab_mut().error_message =
                            Some(format!("Failed to load diffs: {e}"));
                    }
                }
                Task::none()
            }

            Message::SearchDiffBack => {
                self.search_diff_content.clear();
                Task::none()
            }

            Message::FileSystemChanged => {
                // Don't refresh while the active tab is performing a full
                // load (e.g. opening a new repo).  Background pagination
                // (is_loading_more_commits) is NOT checked here — the
                // "don't shrink" guard in apply_payload already prevents
                // a stale refresh from overwriting a larger paginated list.
                // Checking is_loading_more_commits here would permanently
                // block refreshes if the flag got stuck (e.g. user switched
                // tabs while pagination was in flight).
                if self.has_repo() && !self.active_tab().is_loading {
                    return self.refresh_active_tab();
                }
                Task::none()
            }

            Message::OpenInEditor(path) => {
                self.active_tab_mut().context_menu = None;
                if matches!(self.editor, gitkraft_core::Editor::None) {
                    self.active_tab_mut().status_message = Some(
                        "No editor configured — select one from the editor dropdown in the toolbar"
                            .into(),
                    );
                    return Task::none();
                }
                if let Some(repo_path) = self.active_tab().repo_path.as_ref() {
                    let full_path = repo_path.join(path);
                    match self.editor.open_file(&full_path) {
                        Ok(()) => {
                            self.active_tab_mut().status_message =
                                Some(format!("Opened in {}", self.editor));
                        }
                        Err(e) => {
                            self.active_tab_mut().error_message =
                                Some(format!("Failed to open editor: {e}"));
                        }
                    }
                }
                Task::none()
            }

            Message::OpenInDefaultProgram(path) => {
                self.active_tab_mut().context_menu = None;
                if let Some(repo_path) = self.active_tab().repo_path.as_ref() {
                    let full_path = repo_path.join(path);
                    if let Err(e) = gitkraft_core::open_file_default(&full_path) {
                        self.active_tab_mut().error_message =
                            Some(format!("Failed to open file: {e}"));
                    }
                }
                Task::none()
            }

            Message::OpenFilesInEditor(paths) => {
                self.active_tab_mut().context_menu = None;
                if matches!(self.editor, gitkraft_core::Editor::None) {
                    self.active_tab_mut().status_message = Some(
                        "No editor configured — select one from the editor dropdown in the toolbar"
                            .into(),
                    );
                    return Task::none();
                }
                if let Some(repo_path) = self.active_tab().repo_path.clone() {
                    let mut last_err: Option<String> = None;
                    for p in paths.iter() {
                        let full_path = repo_path.join(p);
                        if let Err(e) = self.editor.open_file(&full_path) {
                            last_err = Some(format!("{p}: {e}"));
                        }
                    }
                    if let Some(e) = last_err {
                        self.active_tab_mut().error_message =
                            Some(format!("Failed to open in editor: {e}"));
                    } else {
                        self.active_tab_mut().status_message =
                            Some(format!("Opened {} file(s) in {}", paths.len(), self.editor));
                    }
                }
                Task::none()
            }

            Message::OpenFilesInDefaultProgram(paths) => {
                self.active_tab_mut().context_menu = None;
                if let Some(repo_path) = self.active_tab().repo_path.clone() {
                    for p in paths.iter() {
                        let full_path = repo_path.join(p);
                        if let Err(e) = gitkraft_core::open_file_default(&full_path) {
                            self.active_tab_mut().error_message =
                                Some(format!("Failed to open file: {e}"));
                            break;
                        }
                    }
                }
                Task::none()
            }

            Message::PreviewFile(path) => {
                self.active_tab_mut().context_menu = None;
                if let Some(repo_path) = self.active_tab().repo_path.clone() {
                    let full_path = repo_path.join(path);
                    let file_path = full_path.display().to_string();
                    git_task!(Message::FilePreviewLoaded, {
                        // A huge file would freeze the editor widget: refuse it up front.
                        const MAX_PREVIEW: u64 = 5 * 1024 * 1024;
                        let size = std::fs::metadata(&full_path).map(|m| m.len()).unwrap_or(0);
                        if size > MAX_PREVIEW {
                            Err(format!(
                                "{} MB is too large to preview",
                                size / (1024 * 1024)
                            ))
                        } else {
                            std::fs::read_to_string(&full_path)
                                .map(|content| (file_path, content))
                                .str_err()
                        }
                    })
                } else {
                    Task::none()
                }
            }

            Message::FilePreviewLoaded(result) => {
                match result {
                    Ok((file_path, content)) => {
                        self.preview_editor =
                            Some(iced::widget::text_editor::Content::with_text(content));
                        self.preview_path = Some(file_path.clone());
                        // Clear the diff view so the preview takes over
                        self.active_tab_mut().selected_diff = None;
                    }
                    Err(e) => {
                        self.active_tab_mut().error_message =
                            Some(format!("Cannot preview file: {e}"));
                    }
                }
                Task::none()
            }

            Message::ShowInFolder(path) => {
                self.active_tab_mut().context_menu = None;
                if let Some(repo_path) = self.active_tab().repo_path.as_ref() {
                    let full_path = repo_path.join(path);
                    if let Err(e) = gitkraft_core::show_in_folder(&full_path) {
                        self.active_tab_mut().error_message =
                            Some(format!("Failed to show in folder: {e}"));
                    }
                }
                Task::none()
            }

            // ── File history overlay ──────────────────────────────────────────────
            Message::ViewFileHistory(path) => {
                let path = path.clone();
                if let Some(repo_path) = self.active_tab().repo_path.clone() {
                    let tab = self.active_tab_mut();
                    tab.blame_path = None; // close blame if open
                    tab.file_history_path = Some(path.clone());
                    tab.file_history_commits.clear();
                    tab.file_history_scroll = 0.0;
                    tab.context_menu = None;
                    tab.status_message = Some(format!(
                        "Loading history for {}…",
                        gitkraft_core::path_basename(&path)
                    ));
                    crate::features::repo::commands::file_history_async(repo_path, path)
                } else {
                    Task::none()
                }
            }

            Message::FileHistoryLoaded(result) => {
                match result {
                    Ok((path, commits)) => {
                        let tab = self.active_tab_mut();
                        tab.file_history_path = Some(path.clone());
                        tab.file_history_commits = commits.clone();
                        tab.status_message = Some(format!(
                            "{} commits touch {}",
                            commits.len(),
                            gitkraft_core::path_basename(path)
                        ));
                    }
                    Err(e) => {
                        let tab = self.active_tab_mut();
                        tab.file_history_path = None;
                        tab.error_message = Some(format!("File history failed: {e}"));
                    }
                }
                Task::none()
            }

            Message::CloseFileHistory => {
                let tab = self.active_tab_mut();
                tab.file_history_path = None;
                tab.file_history_commits = Vec::new();
                tab.file_history_scroll = 0.0;
                Task::none()
            }

            Message::FileHistoryScrolled(y) => {
                self.active_tab_mut().file_history_scroll = *y;
                Task::none()
            }

            Message::SelectFileHistoryCommit(oid) => {
                let oid = oid.clone();
                let repo_path = self.active_tab().repo_path.clone();
                {
                    let tab = self.active_tab_mut();
                    tab.file_history_path = None;
                    tab.file_history_commits.clear();
                    tab.selected_commit_oid = Some(oid.clone());
                    tab.commit_files.clear();
                    tab.selected_diff = None;
                    tab.show_commit_detail = true;
                }
                if let Some(path) = repo_path {
                    crate::features::commits::commands::load_commit_file_list(path, oid)
                } else {
                    Task::none()
                }
            }

            // ── Blame overlay ─────────────────────────────────────────────────────
            Message::ViewFileBlame(path) => {
                let path = path.clone();
                if let Some(repo_path) = self.active_tab().repo_path.clone() {
                    let tab = self.active_tab_mut();
                    tab.file_history_path = None; // close history if open
                    tab.blame_path = Some(path.clone());
                    tab.blame_lines.clear();
                    tab.blame_scroll = 0.0;
                    tab.context_menu = None;
                    tab.status_message = Some(format!(
                        "Loading blame for {}…",
                        gitkraft_core::path_basename(&path)
                    ));
                    crate::features::repo::commands::blame_file_async(repo_path, path)
                } else {
                    Task::none()
                }
            }

            Message::FileBlameLoaded(result) => {
                match result {
                    Ok((path, lines)) => {
                        let tab = self.active_tab_mut();
                        tab.blame_path = Some(path.clone());
                        tab.blame_lines = lines.clone();
                        tab.status_message = Some(format!(
                            "Blame: {} ({} lines)",
                            gitkraft_core::path_basename(path),
                            lines.len()
                        ));
                    }
                    Err(e) => {
                        let tab = self.active_tab_mut();
                        tab.blame_path = None;
                        tab.error_message = Some(format!("Blame failed: {e}"));
                    }
                }
                Task::none()
            }

            Message::CloseFileBlame => {
                let tab = self.active_tab_mut();
                tab.blame_path = None;
                tab.blame_lines = Vec::new();
                tab.blame_scroll = 0.0;
                // Also dismiss context menu and search overlay on Escape.
                tab.context_menu = None;
                self.show_about = false;
                self.branch_sheet_open = false;
                if self.search_visible {
                    self.search_visible = false;
                    self.search_query = String::new();
                    self.search_results = Vec::new();
                    self.search_selected = None;
                    self.search_diff_files = Vec::new();
                    self.search_diff_selected = HashSet::new();
                    self.search_diff_content = Vec::new();
                    self.search_diff_oid = None;
                }
                Task::none()
            }

            Message::BlameScrolled(y) => {
                self.active_tab_mut().blame_scroll = *y;
                Task::none()
            }

            // ── File deletion ─────────────────────────────────────────────────────
            Message::DeleteFile(path) => {
                let tab = self.active_tab_mut();
                tab.context_menu = None;
                tab.pending_delete_file = Some(path.clone());
                tab.status_message = Some(format!(
                    "Delete '{}' — press Confirm to delete permanently",
                    gitkraft_core::path_basename(path)
                ));
                Task::none()
            }

            Message::ConfirmDeleteFile => {
                let path = self.active_tab().pending_delete_file.clone();
                let repo_path = self.active_tab().repo_path.clone();
                if let (Some(file_path), Some(repo_path)) = (path, repo_path) {
                    let tab = self.active_tab_mut();
                    tab.pending_delete_file = None;
                    tab.is_loading = true;
                    tab.status_message = Some(format!(
                        "Deleting '{}'…",
                        gitkraft_core::path_basename(&file_path)
                    ));
                    crate::features::repo::commands::delete_file_async(repo_path, file_path)
                } else {
                    Task::none()
                }
            }

            Message::CancelDeleteFile => {
                let tab = self.active_tab_mut();
                tab.pending_delete_file = None;
                tab.status_message = None;
                Task::none()
            }

            Message::PreviewEditorAction(action) => {
                if let Some(ref mut content) = self.preview_editor {
                    content.perform(action.clone());
                }
                Task::none()
            }

            Message::ClosePreview => {
                clear_preview!(self);
                Task::none()
            }

            Message::HoverCommit(idx) => {
                self.active_tab_mut().hovered_commit = *idx;
                Task::none()
            }

            Message::ToggleBranchSheet => {
                self.branch_sheet_open = !self.branch_sheet_open;
                self.branch_sheet_query.clear();
                Task::none()
            }
            Message::CloseBranchSheet => {
                self.branch_sheet_open = false;
                Task::none()
            }
            Message::ToggleBranchSheetExpanded => {
                self.branch_sheet_expanded = !self.branch_sheet_expanded;
                Task::none()
            }
            Message::BranchSheetQuery(q) => {
                self.branch_sheet_query = q.clone();
                Task::none()
            }
            Message::BranchFilter(q) => {
                self.branch_filter = q.clone();
                Task::none()
            }
            Message::StashFilter(q) => {
                self.stash_filter = q.clone();
                Task::none()
            }
            Message::BranchSheetCheckout(name, remote) => {
                self.branch_sheet_open = false;
                let next = if *remote {
                    Message::CheckoutRemoteBranch(name.clone())
                } else {
                    Message::CheckoutBranch(name.clone())
                };
                self.update(next)
            }

            Message::Noop => Task::none(),

            Message::CherryPickCommits(oids) => {
                let oids = oids.clone();
                with_repo!(
                    self,
                    dismiss,
                    loading,
                    format!("Cherry-picking {} commit(s)…", oids.len()),
                    |path| crate::features::repo::commands::cherry_pick_commits_async(path, oids)
                )
            }

            Message::RevertCommits(oids) => {
                let oids = oids.clone();
                with_repo!(
                    self,
                    dismiss,
                    loading,
                    format!("Reverting {} commit(s)…", oids.len()),
                    |path| crate::features::repo::commands::revert_commits_async(path, oids)
                )
            }
        }
    }
}

#[cfg(test)]
mod tray_tests {
    use super::*;
    use crate::features::hub::{HubMessage, HubState};
    use gitkraft_settings::dashboard::Dashboard;

    fn app_with_hub() -> GitKraft {
        let mut app = GitKraft::new();
        app.hub = Some(Box::new(HubState::detached(Dashboard { sections: vec![] })));
        app
    }

    #[test]
    fn closing_the_hub_keeps_it_running_only_when_there_is_a_tray() {
        let mut app = app_with_hub();
        app.tray_on = true;
        let _ = app.update(Message::Hub(HubMessage::Close));
        assert!(app.hub.is_some() && app.hub_hidden, "scheduler stays alive");
        let _ = app.update(Message::Hub(HubMessage::Open));
        assert!(!app.hub_hidden, "opening shows it again");
        app.tray_on = false;
        let _ = app.update(Message::Hub(HubMessage::Close));
        assert!(app.hub.is_none(), "without a tray the hub is dropped");
    }

    #[test]
    fn the_tray_menu_describes_the_hub_and_flips_the_settings() {
        let mut app = GitKraft::new();
        app.editor = gitkraft_core::Editor::None;
        let info = app.tray_info();
        assert!(!info.hub_up && !info.runs_schedule && info.jobs == 0);
        let (autostart, close) = (app.autostart, app.close_to_tray);
        let _ = app.update(Message::Tray(crate::tray::TrayCommand::ToggleAutostart));
        let _ = app.update(Message::Tray(crate::tray::TrayCommand::ToggleCloseToTray));
        assert_eq!(app.autostart, !autostart);
        assert_eq!(app.close_to_tray, !close);
        assert_eq!(app.tray_info().autostart, !autostart);
    }
}
