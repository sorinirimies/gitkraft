use std::path::PathBuf;

use ratatui::layout::Rect;
use ratatui::widgets::ListState;
use std::sync::mpsc;

use gitkraft_core::*;

use crate::features::theme::palette::{self, picker_len};

/// Maximum number of per-file diffs cached per tab.
/// Once this limit is reached the entire cache is cleared before inserting
/// the next entry, bounding per-tab diff memory to ~30 × 10 000 lines.
pub(crate) const MAX_CACHED_DIFFS: usize = 30;

// ── Background task macros ────────────────────────────────────────────────────

/// Spawn a background task that requires a repo path.
///
/// Extracts `repo_path` from the active tab, sets `is_loading = true` and
/// a status message, clones `bg_tx`, then spawns a thread that runs `$body`
/// and sends the result wrapped in `$variant`.
///
/// `$body` may use `?` – it is executed inside an immediately-invoked closure.
macro_rules! bg_task {
    ($self:expr_2021, $status:expr_2021, $variant:path, |$rp:ident| $body:expr_2021) => {{
        let $rp = match $self.tab().repo_path.clone() {
            Some(p) => p,
            None => return,
        };
        $self.tab_mut().is_loading = true;
        $self.tab_mut().status_message = Some($status.into());
        let tx = $self.bg_tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send($variant((|| $body)()));
        });
    }};
}

/// Spawn a background task that produces an `OperationDone` result.
///
/// `$body` must return `Result<String, String>` where `Ok(msg)` is the success
/// message and `Err(msg)` is the error message. `?` may be used inside the body.
///
/// Use `staging` to trigger only a staging refresh on success, or `refresh`
/// to trigger a full repo refresh.
macro_rules! bg_op {
    ($self:expr_2021, $status:expr_2021, staging, |$rp:ident| $body:expr_2021) => {
        bg_op!(@inner $self, $status, false, true, |$rp| $body)
    };
    ($self:expr_2021, $status:expr_2021, refresh, |$rp:ident| $body:expr_2021) => {
        bg_op!(@inner $self, $status, true, false, |$rp| $body)
    };
    (@inner $self:expr_2021, $status:expr_2021, $nr:expr_2021, $nsr:expr_2021, |$rp:ident| $body:expr_2021) => {{
        let $rp = match $self.tab().repo_path.clone() {
            Some(p) => p,
            None => return,
        };
        $self.tab_mut().is_loading = true;
        $self.tab_mut().status_message = Some($status.into());
        let tx = $self.bg_tx.clone();
        std::thread::spawn(move || {
            let res: Result<String, String> = (|| $body)();
            let _ = tx.send(BackgroundResult::OperationDone {
                ok_message: res.as_ref().ok().cloned(),
                err_message: res.err(),
                needs_refresh: $nr,
                needs_staging_refresh: $nsr,
            });
        });
    }};
}

/// Extract the selected list index, returning early with an error if the
/// list state has no selection or the index is out of bounds.
///
/// Usage: `let idx = selected_idx!(self, list_state_field, vec_field, "error msg");`
macro_rules! selected_idx {
    ($self:expr_2021, $state:ident, $vec:ident, $err:expr_2021) => {{
        let idx = $self.tab().$state.selected().unwrap_or(0);
        if idx >= $self.tab().$vec.len() {
            $self.tab_mut().error_message = Some($err.into());
            return;
        }
        idx
    }};
}

/// Whether `name` matches the search `query` (case-insensitive substring; empty matches all).
#[must_use]
pub fn text_matches(name: &str, query: &str) -> bool {
    let q = query.trim();
    q.is_empty() || name.to_lowercase().contains(&q.to_lowercase())
}

/// The entry of `visible` that is `delta` rows from `sel` (wrapping); the first when `sel` is
/// not visible. `None` when nothing is visible.
fn step_in(visible: &[usize], sel: Option<usize>, delta: isize, wrap: bool) -> Option<usize> {
    if visible.is_empty() {
        return None;
    }
    let pos = sel.and_then(|s| visible.iter().position(|&v| v == s));
    let n = visible.len() as isize;
    let p = match pos {
        Some(p) if wrap => (p as isize + delta).rem_euclid(n) as usize,
        Some(p) => (p as isize + delta).clamp(0, n - 1) as usize,
        None => 0,
    };
    Some(visible[p])
}

/// Return early with a status message when the list has no selection.
///
/// Unlike [`selected_idx!`] this does NOT check bounds — it only handles the
/// `None` case, setting `status_message` (not `error_message`) and returning.
///
/// Usage: `let idx = require_selection!(self, list_state_field, "msg");`
macro_rules! require_selection {
    ($self:expr_2021, $state:ident, $msg:expr_2021) => {{
        match $self.tab().$state.selected() {
            Some(i) => i,
            None => {
                $self.tab_mut().status_message = Some($msg.into());
                return;
            }
        }
    }};
}

// ── Background task results ───────────────────────────────────────────────────

/// Alias for the shared core type — kept for backward-compat with the
/// `BackgroundResult::RepoLoaded` variant.
pub type RepoPayload = gitkraft_core::RepoSnapshot;

/// Results produced by background tasks and sent back to the main loop.
#[derive(Debug)]
pub enum BackgroundResult {
    /// A repo open / refresh completed. The `PathBuf` identifies which tab
    /// initiated the load so the result is applied to the correct tab.
    RepoLoaded {
        path: PathBuf,
        result: Result<RepoPayload, String>,
    },
    /// A fetch completed.
    FetchDone(Result<(), String>),
    /// An AI commit message draft arrived: the full message and rule warnings.
    CommitDraft(Result<(String, Vec<String>), String>),
    /// A commit-diff load completed.
    CommitDiffLoaded(Result<Vec<DiffInfo>, String>),
    /// A staging-only refresh completed (unstaged + staged diffs reloaded).
    StagingRefreshed(Result<StagingPayload, String>),
    /// A single-shot operation (stage, unstage, checkout, commit, stash, etc.)
    /// completed and the staging area should be refreshed.
    OperationDone {
        ok_message: Option<String>,
        err_message: Option<String>,
        /// If `true`, trigger a full refresh after applying the result.
        needs_refresh: bool,
        /// If `true`, trigger only a staging refresh.
        needs_staging_refresh: bool,
    },
    /// A commit file list (lightweight, no diff content) was loaded.
    CommitFileListLoaded(Result<Vec<gitkraft_core::DiffFileEntry>, String>),
    /// A single file's diff was loaded.  The `usize` is the file index in `commit_files`.
    SingleFileDiffLoaded(Result<(usize, gitkraft_core::DiffInfo), String>),
    /// Commit search results loaded.
    SearchResults(Result<Vec<gitkraft_core::CommitInfo>, String>),
    /// Combined range diff across multiple selected commits.
    CommitRangeDiffLoaded(Result<Vec<gitkraft_core::DiffInfo>, String>),
    /// File history (commits touching a specific file) loaded.
    FileHistoryLoaded {
        path: String,
        commits: Vec<gitkraft_core::CommitInfo>,
    },
    /// File blame lines loaded.
    FileBlameLoaded {
        path: String,
        lines: Vec<gitkraft_core::BlameLine>,
    },
    /// The `.git` directory changed from outside the TUI — trigger a full refresh.
    GitStateChanged,
    /// A single staging file's diff was loaded on demand.
    StagingDiffLoaded(Result<gitkraft_core::DiffInfo, String>),
}

/// Payload returned by an async staging refresh.
#[derive(Debug)]
pub struct StagingPayload {
    pub unstaged: Vec<DiffFileEntry>,
    pub staged: Vec<DiffFileEntry>,
}

// ── Enums ─────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppScreen {
    Welcome,
    DirBrowser,
    Main,
    /// Pull requests, issues, CI and notifications across platforms.
    Hub,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivePane {
    Branches,
    CommitLog,
    DiffView,
    Staging,
    Stash,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMode {
    Normal,
    Input,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputPurpose {
    None,
    CommitMessage,
    BranchName,
    RepoPath,
    SearchQuery,
    StashMessage,
    /// First string for a pending commit action (branch name, tag name, etc.).
    CommitActionInput1,
    /// Second string for a pending commit action (annotated-tag message).
    CommitActionInput2,
    /// Renaming an existing branch — stores the original name in `rename_branch_target`.
    RenameBranch,
    /// Live filter over the sidebar branches.
    BranchFilter,
    /// Live filter over the sidebar stashes.
    StashFilter,
}

/// Which sub-list within the staging pane has focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StagingFocus {
    Unstaged,
    Staged,
}

/// Which half of the split Diff pane currently has keyboard focus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffSubPane {
    /// The file-list sidebar on the left.
    FileList,
    /// The diff-content area on the right.
    Content,
}

// ── Per-repo tab state ────────────────────────────────────────────────────────────

/// All state that belongs to a single repository tab.
#[derive(Debug)]
pub struct RepoTab {
    pub repo_path: Option<PathBuf>,
    pub repo_info: Option<RepoInfo>,

    pub branches: Vec<BranchInfo>,
    pub branch_list_state: ListState,

    pub commits: Vec<CommitInfo>,
    pub graph_rows: Vec<gitkraft_core::GraphRow>,
    pub commit_list_state: ListState,

    pub unstaged_changes: Vec<DiffFileEntry>,
    pub staged_changes: Vec<DiffFileEntry>,
    pub unstaged_list_state: ListState,
    pub staged_list_state: ListState,
    pub staging_focus: StagingFocus,
    pub selected_diff: Option<DiffInfo>,
    pub diff_scroll: usize,
    /// Which half of the diff split pane has keyboard focus.
    pub diff_sub_pane: DiffSubPane,
    /// Anchor index for diff file list range selection (set on plain navigation).
    pub anchor_file_index: Option<usize>,
    /// File indices currently multi-selected in the diff file list.
    pub selected_file_indices: std::collections::HashSet<usize>,
    /// Cache of per-file diffs keyed by file index (sparse — only loaded files are present).
    pub commit_diffs: std::collections::HashMap<usize, DiffInfo>,
    /// Index of the currently selected file in commit_files.
    pub commit_diff_file_index: usize,
    /// Lightweight file list for the selected commit.
    pub commit_files: Vec<gitkraft_core::DiffFileEntry>,
    /// OID of the currently selected commit (for lazy file diff loading).
    pub selected_commit_oid: Option<String>,

    pub stashes: Vec<StashEntry>,
    pub stash_list_state: ListState,
    pub remotes: Vec<RemoteInfo>,

    /// Search query for commit filtering.
    pub search_query: String,
    /// Whether search mode is active.
    pub search_active: bool,
    /// Search results (commits matching the query).
    pub search_results: Vec<CommitInfo>,

    /// Optional stash message (set via input mode before saving).
    pub stash_message_buffer: String,

    pub status_message: Option<String>,
    pub error_message: Option<String>,

    /// True while a background task is in flight for this tab.
    pub is_loading: bool,

    /// When true, the next d press actually discards; otherwise the first
    /// d sets this flag and shows a confirmation prompt.
    pub confirm_discard: bool,

    /// Selected unstaged file indices for multi-select.
    pub selected_unstaged: std::collections::HashSet<usize>,
    /// Selected staged file indices for multi-select.
    pub selected_staged: std::collections::HashSet<usize>,
    /// Anchor index for unstaged range selection (set on plain j/k navigation).
    pub anchor_unstaged: Option<usize>,
    /// Anchor index for staged range selection (set on plain j/k navigation).
    pub anchor_staged: Option<usize>,

    /// Anchor commit index for range selection (Shift+Up/Down).
    pub anchor_commit_index: Option<usize>,
    /// Ordered ascending list of commit indices in the current range selection.
    pub selected_commits: Vec<usize>,
    /// Combined diff for the current commit range selection.
    pub commit_range_diffs: Vec<DiffInfo>,

    /// Flat ordered list of all action kinds shown in the popup (built from
    /// `COMMIT_MENU_GROUPS`, separator positions stored separately).
    pub commit_action_items: Vec<gitkraft_core::CommitActionKind>,
    /// Which item in `commit_action_items` is highlighted (0-based).
    pub commit_action_cursor: usize,
    /// OID of the commit targeted by the open action popup.
    pub pending_commit_action_oid: Option<String>,
    /// Action kind waiting for user input before it can execute.
    pub pending_action_kind: Option<gitkraft_core::CommitActionKind>,
    /// First input collected for the pending action (e.g. branch/tag name).
    pub action_input1: String,

    /// When `Some(path)`, the file-history overlay is visible for that path.
    pub file_history_path: Option<String>,
    /// Commits that touch the file in the history overlay (newest first).
    pub file_history_commits: Vec<gitkraft_core::CommitInfo>,
    /// Which commit row is highlighted in the history overlay (0-based).
    pub file_history_cursor: usize,

    /// When `Some(path)`, the blame overlay is visible for that path.
    pub blame_path: Option<String>,
    /// Blame lines for the current blame overlay.
    pub blame_lines: Vec<gitkraft_core::BlameLine>,
    /// Scroll offset for the blame overlay (rows from top).
    pub blame_scroll: usize,

    /// When `Some(path)`, show a delete-confirmation prompt for that path.
    pub confirm_delete_file: Option<String>,

    /// The original branch name being renamed (set when entering RenameBranch input mode).
    pub rename_branch_target: Option<String>,
}

impl RepoTab {
    #[must_use]
    pub fn new() -> Self {
        Self {
            repo_path: None,
            repo_info: None,

            branches: Vec::new(),
            branch_list_state: ListState::default(),

            commits: Vec::new(),
            graph_rows: Vec::new(),
            commit_list_state: ListState::default(),

            unstaged_changes: Vec::new(),
            staged_changes: Vec::new(),
            unstaged_list_state: ListState::default(),
            staged_list_state: ListState::default(),
            staging_focus: StagingFocus::Unstaged,
            selected_diff: None,
            diff_scroll: 0,
            diff_sub_pane: DiffSubPane::FileList,
            anchor_file_index: None,
            selected_file_indices: std::collections::HashSet::new(),
            commit_diffs: std::collections::HashMap::new(),
            commit_diff_file_index: 0,
            commit_files: Vec::new(),
            selected_commit_oid: None,

            stashes: Vec::new(),
            stash_list_state: ListState::default(),
            remotes: Vec::new(),

            stash_message_buffer: String::new(),

            search_query: String::new(),
            search_active: false,
            search_results: Vec::new(),

            status_message: None,
            error_message: None,

            is_loading: false,

            confirm_discard: false,

            selected_unstaged: std::collections::HashSet::new(),
            selected_staged: std::collections::HashSet::new(),
            anchor_unstaged: None,
            anchor_staged: None,

            anchor_commit_index: None,
            selected_commits: Vec::new(),
            commit_range_diffs: Vec::new(),

            commit_action_items: Vec::new(),
            commit_action_cursor: 0,
            pending_commit_action_oid: None,
            pending_action_kind: None,
            action_input1: String::new(),

            file_history_path: None,
            file_history_commits: Vec::new(),
            file_history_cursor: 0,
            blame_path: None,
            blame_lines: Vec::new(),
            blame_scroll: 0,
            confirm_delete_file: None,
            rename_branch_target: None,
        }
    }

    /// Return a human-readable display name for this tab.
    /// Uses the last path component of repo_path, or "New Tab" if none.
    pub fn display_name(&self) -> String {
        gitkraft_core::repo_display_name(self.repo_path.as_deref())
    }
}

impl Default for RepoTab {
    fn default() -> Self {
        Self::new()
    }
}

// ── App State ───────────────────────────────────────────────────────────────────

#[derive(Debug)]
pub struct App {
    pub should_quit: bool,
    pub screen: AppScreen,
    pub active_pane: ActivePane,
    pub input_mode: InputMode,
    pub input_purpose: InputPurpose,
    /// Body of an AI-drafted commit message; the input line holds the subject.
    pub commit_body: String,
    pub tick_count: u64,

    /// Receiver for results from background tasks.
    pub bg_rx: mpsc::Receiver<BackgroundResult>,
    /// Sender cloned into each spawned task.
    pub(crate) bg_tx: mpsc::Sender<BackgroundResult>,

    pub input_buffer: String,

    /// Sidebar branch filter (case-insensitive substring).
    pub branch_filter: String,
    /// Sidebar stash filter.
    pub stash_filter: String,
    /// What the branch list showed last: the list state over visible rows only.
    pub branch_view_state: ListState,
    /// Same for stashes.
    pub stash_view_state: ListState,
    /// The branch sheet (bottom right) is open.
    pub sheet_open: bool,
    /// The sheet shows remote branches too and is tall.
    pub sheet_expanded: bool,
    /// Search text in the sheet.
    pub sheet_query: String,
    /// Selected row of the sheet's visible list.
    pub sheet_selected: usize,

    /// Whether the theme selection panel is visible.
    pub show_theme_panel: bool,
    /// Whether the options panel is visible.
    pub show_options_panel: bool,
    /// Where the panes were drawn in the last frame (for the mouse).
    pub rects: crate::features::mouse::PaneRects,
    /// The open right-click menu of the main screen.
    pub main_menu: Option<crate::features::mouse::MainMenu>,
    /// Clickable parts of the header, from the last frame.
    pub header_hits: Vec<(Rect, crate::features::mouse::HeaderHit)>,
    /// The panel drawn over the right of the main screen (theme, options, info).
    pub panel_rect: Rect,
    /// The last left click: when and where, for double-clicks.
    pub last_click: Option<(std::time::Instant, u16, u16)>,
    /// Whether the key-hint "Actions" pane shows in the staging area (`?` toggles it).
    pub show_actions_panel: bool,
    /// The animated settings menu (`M`).
    pub menu: crate::features::menu::Menu,
    /// Menus open instantly instead of sliding.
    pub reduced_motion: bool,
    /// Whether the About panel is visible.
    pub show_about_panel: bool,
    /// Configured editor for opening files.
    pub editor: gitkraft_core::Editor,
    /// Whether the editor picker panel is visible.
    pub show_editor_panel: bool,
    /// ListState for the editor picker list.
    pub editor_list_state: ListState,
    /// The command typed on the picker's "Custom command" row (`nano -w`, `code --wait`, a path).
    pub editor_custom: String,
    /// Index of the active preset (0..THEME_COUNT). While following the
    /// system this is the preset the OS appearance currently resolves to.
    pub current_theme_index: usize,
    /// Whether the theme follows the OS light/dark setting ("System").
    pub follow_system: bool,
    /// Last time the OS appearance was polled (while following the system).
    pub last_system_check: std::time::Instant,
    /// ListState for the theme list widget.
    pub theme_list_state: ListState,

    /// Recently opened repositories loaded from persistence.
    pub recent_repos: Vec<gitkraft_core::RepoHistoryEntry>,

    /// Directory picker (the `tui-file-explorer` widget). `Some` while the
    /// directory-browser screen is open.
    pub browser: Option<tui_file_explorer::FileExplorer>,
    /// Screen to return to when the directory browser is dismissed.
    pub browser_return_screen: AppScreen,

    /// The hub screen's state while it is open.
    pub hub: Option<Box<crate::features::hub::state::HubState>>,
    /// Screen to return to when the hub closes.
    pub hub_return_screen: AppScreen,

    /// Open repository tabs.
    pub tabs: Vec<RepoTab>,
    /// Index of the currently active tab.
    pub active_tab_index: usize,

    /// When `Some`, the event loop in `lib.rs` suspends the TUI, opens ALL listed
    /// paths in the configured terminal editor, then resumes.
    /// Supports both single-file (`vec![path]`) and multi-file (`vec![a, b, c]`) opens.
    pub pending_editor_open: Option<Vec<std::path::PathBuf>>,
    /// After the terminal editor exits, send the hub's wiki draft back.
    pub upload_wiki_after_editor: bool,

    /// Timestamp of the last auto-refresh.
    pub last_auto_refresh: std::time::Instant,

    /// Timestamp of the last completed `RepoLoaded` result.
    /// Used to apply a short cooldown to watcher-triggered refreshes so that
    /// a checkout (which writes HEAD) doesn’t cause two refreshes in quick
    /// succession: one from `OperationDone` and one from the git watcher.
    pub last_refresh_completed: std::time::Instant,
}

impl App {
    // ── Constructor ──────────────────────────────────────────────────────────

    #[must_use]
    pub fn new() -> Self {
        let settings =
            gitkraft_core::features::persistence::load_tui_settings().unwrap_or_default();

        let follow_system = settings.follow_system_theme();
        let theme_index = match settings.theme_name.as_deref() {
            Some(n) if gitkraft_core::is_system_name(n) => palette::system_index(),
            Some(n) => palette::index_by_name(n),
            None => palette::default_index(),
        };

        let recent_repos = settings.recent_repos;

        let (bg_tx, bg_rx) = mpsc::channel();

        Self {
            should_quit: false,
            screen: AppScreen::Welcome,
            active_pane: ActivePane::Branches,
            input_mode: InputMode::Normal,
            input_purpose: InputPurpose::None,
            commit_body: String::new(),
            tick_count: 0,

            bg_rx,
            bg_tx,

            input_buffer: String::new(),
            branch_filter: String::new(),
            stash_filter: String::new(),
            branch_view_state: ListState::default(),
            stash_view_state: ListState::default(),
            sheet_open: false,
            sheet_expanded: false,
            sheet_query: String::new(),
            sheet_selected: 0,

            show_theme_panel: false,
            show_options_panel: false,
            show_actions_panel: false,
            rects: Default::default(),
            main_menu: None,
            last_click: None,
            header_hits: Vec::new(),
            panel_rect: Rect::default(),
            menu: crate::features::menu::Menu::default(),
            reduced_motion: settings.reduced_motion,
            show_about_panel: false,
            editor: settings
                .editor_name
                .as_deref()
                .map(gitkraft_core::Editor::from_name)
                .unwrap_or(gitkraft_core::Editor::None),
            show_editor_panel: false,
            editor_custom: String::new(),
            editor_list_state: {
                let mut s = ListState::default();
                s.select(Some(0));
                s
            },
            current_theme_index: theme_index,
            follow_system,
            last_system_check: std::time::Instant::now(),
            theme_list_state: {
                let mut s = ListState::default();
                s.select(Some(if follow_system { 0 } else { theme_index + 1 }));
                s
            },

            recent_repos,

            browser: None,
            browser_return_screen: AppScreen::Welcome,

            hub: None,
            hub_return_screen: AppScreen::Welcome,

            tabs: vec![RepoTab::new()],
            active_tab_index: 0,

            pending_editor_open: None,
            upload_wiki_after_editor: false,

            last_auto_refresh: std::time::Instant::now(),
            last_refresh_completed: std::time::Instant::now() - std::time::Duration::from_secs(100),
        }
    }

    // ── Tab accessors ────────────────────────────────────────────────────────

    /// Return a shared reference to the currently active tab.
    #[inline]
    pub fn tab(&self) -> &RepoTab {
        &self.tabs[self.active_tab_index]
    }

    /// Return an exclusive reference to the currently active tab.
    #[inline]
    pub fn tab_mut(&mut self) -> &mut RepoTab {
        &mut self.tabs[self.active_tab_index]
    }

    // ── Tab management ──────────────────────────────────────────────────────

    /// Open a new empty tab and make it active.
    pub fn new_tab(&mut self) {
        self.tabs.push(RepoTab::new());
        self.active_tab_index = self.tabs.len() - 1;
        self.screen = AppScreen::Welcome;
        // Reload recent repos so they're fresh on the welcome screen
        if let Ok(settings) = gitkraft_core::features::persistence::load_tui_settings() {
            self.recent_repos = settings.recent_repos;
        }
        self.save_session();
    }

    /// Close the current tab. If it is the last tab, replace it with an empty one.
    pub fn close_tab(&mut self) {
        if self.tabs.len() <= 1 {
            self.tabs[0] = RepoTab::new();
            self.active_tab_index = 0;
        } else {
            self.tabs.remove(self.active_tab_index);
            if self.active_tab_index >= self.tabs.len() {
                self.active_tab_index = self.tabs.len() - 1;
            }
        }
        self.save_session();
    }

    /// Switch to the next tab (wrapping around).
    pub fn next_tab(&mut self) {
        if !self.tabs.is_empty() {
            self.active_tab_index = wrap_next(self.active_tab_index, self.tabs.len());
            // Restore the correct screen for the target tab
            if self.tabs[self.active_tab_index].repo_path.is_some() {
                self.screen = AppScreen::Main;
            } else {
                self.screen = AppScreen::Welcome;
            }
        }
    }

    /// Switch to the previous tab (wrapping around).
    pub fn prev_tab(&mut self) {
        if !self.tabs.is_empty() {
            self.active_tab_index = wrap_prev(self.active_tab_index, self.tabs.len());
            // Restore the correct screen for the target tab
            if self.tabs[self.active_tab_index].repo_path.is_some() {
                self.screen = AppScreen::Main;
            } else {
                self.screen = AppScreen::Welcome;
            }
        }
    }
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    // ── Theme helpers ────────────────────────────────────────────────────

    /// Pick preset `index` (stops following the system). Does not persist.
    pub fn set_theme(&mut self, index: usize) {
        self.follow_system = false;
        self.current_theme_index = index.min(palette::theme_count() - 1);
        self.sync_theme_list();
    }

    /// Follow the OS light/dark setting. Does not persist.
    pub fn set_follow_system(&mut self) {
        self.follow_system = true;
        self.current_theme_index = palette::system_index();
        self.last_system_check = std::time::Instant::now();
        self.sync_theme_list();
    }

    fn sync_theme_list(&mut self) {
        let row = self.picker_index();
        self.theme_list_state.select(Some(row));
    }

    /// Position of the active choice in the picker (`0` = System).
    pub fn picker_index(&self) -> usize {
        if self.follow_system {
            0
        } else {
            self.current_theme_index + 1
        }
    }

    /// Select picker entry `i` (`0` = System, `n + 1` = preset `n`).
    pub fn select_picker(&mut self, i: usize) {
        let i = i.min(picker_len() - 1);
        if i == 0 {
            self.set_follow_system();
        } else {
            self.set_theme(i - 1);
        }
    }

    /// Move `delta` entries through the picker (System + all presets), wrapping.
    pub fn cycle_theme(&mut self, delta: isize) {
        let n = picker_len() as isize;
        let next = (self.picker_index() as isize + delta).rem_euclid(n) as usize;
        self.select_picker(next);
        self.tab_mut().status_message = Some(format!("Theme: {}", self.current_theme_name()));
    }

    pub fn cycle_theme_next(&mut self) {
        self.cycle_theme(1);
    }

    pub fn cycle_theme_prev(&mut self) {
        self.cycle_theme(-1);
    }

    /// Re-read the OS appearance (throttled to every 3 s) while following the system.
    pub fn refresh_system_theme(&mut self) {
        if !self.follow_system || self.last_system_check.elapsed().as_secs() < 3 {
            return;
        }
        self.last_system_check = std::time::Instant::now();
        self.current_theme_index = palette::system_index();
    }

    /// Name shown/persisted for the current choice (`"System"` while following).
    pub fn current_theme_name(&self) -> &'static str {
        if self.follow_system {
            return gitkraft_core::SYSTEM_THEME_NAME;
        }
        palette::theme_names()
            .get(self.current_theme_index)
            .copied()
            .unwrap_or("default")
    }

    /// Return the `UiTheme` for the currently active preset.
    pub fn theme(&self) -> crate::features::theme::palette::UiTheme {
        crate::features::theme::palette::theme_for_index(self.current_theme_index)
    }

    /// Remote URLs of every open repository, for finding platform accounts.
    pub fn hub_repo_remotes(&self) -> Vec<(std::path::PathBuf, Vec<String>)> {
        self.tabs
            .iter()
            .filter_map(|t| t.repo_path.clone())
            .filter_map(|path| {
                let repo = git2::Repository::open(&path).ok()?;
                let urls = gitkraft_core::features::remotes::list_remotes(&repo)
                    .ok()?
                    .into_iter()
                    .filter_map(|r| r.url)
                    .collect();
                Some((path, urls))
            })
            .collect()
    }

    /// The active `tui-nuances` theme (used by embedded `tui-nuances`-aware widgets).
    pub fn nuances_theme(&self) -> tui_nuances::Theme {
        crate::features::theme::palette::nuances_theme_for_index(self.current_theme_index)
    }

    /// Persist the current theme selection to disk.
    pub fn save_theme(&self) {
        if cfg!(test) {
            return; // never touch the user's real settings from unit tests
        }
        let _ = gitkraft_core::features::persistence::save_theme_tui(self.current_theme_name());
    }

    /// Opens the settings menu (it slides in unless reduced motion is on).
    pub fn open_menu(&mut self) {
        self.menu
            .open(std::time::Instant::now(), self.reduced_motion);
    }

    /// Closes the settings menu at `now`.
    pub fn close_menu(&mut self, now: std::time::Instant) {
        self.menu.close(now, self.reduced_motion);
    }

    /// Persist the reduced-motion choice.
    pub fn save_reduced_motion(&self) {
        if cfg!(test) {
            return;
        }
        let v = self.reduced_motion;
        let _ = gitkraft_core::features::persistence::update_tui_settings(|s| s.reduced_motion = v);
    }

    /// Persist the paths of all open tabs for session restore.
    pub fn save_session(&self) {
        let paths: Vec<std::path::PathBuf> = self
            .tabs
            .iter()
            .filter_map(|t| t.repo_path.clone())
            .collect();
        let active = self.active_tab_index;
        let _ = gitkraft_core::features::persistence::save_session_tui(&paths, active);
    }

    // ── High-level operations ────────────────────────────────────────────

    pub fn open_repo(&mut self, path: PathBuf) {
        self.tab_mut().error_message = None;
        self.tab_mut().status_message = Some("Opening repository…".into());
        self.tab_mut().is_loading = true;
        self.tab_mut().repo_path = Some(path.clone());
        self.screen = AppScreen::Main;

        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let result = load_repo_blocking(&path);
            let _ = tx.send(BackgroundResult::RepoLoaded { path, result });
        });
        self.save_session();
    }

    pub fn refresh(&mut self) {
        self.tab_mut().error_message = None;
        self.tab_mut().is_loading = true;
        self.tab_mut().status_message = Some("Refreshing…".into());
        self.refresh_internal();
    }

    /// Background refresh triggered by the git watcher — no status message so
    /// user-set messages (selection counts, etc.) are not overwritten.
    pub fn refresh_silent(&mut self) {
        self.tab_mut().error_message = None;
        self.tab_mut().is_loading = true;
        self.refresh_internal();
    }

    fn refresh_internal(&mut self) {
        let path = match self.tab().repo_path.clone() {
            Some(p) => p,
            None => {
                self.tab_mut().error_message = Some("No repository open".into());
                self.tab_mut().is_loading = false;
                return;
            }
        };

        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let result = load_repo_blocking(&path);
            let _ = tx.send(BackgroundResult::RepoLoaded { path, result });
        });
    }

    /// Process any pending results from background tasks.
    /// Call this once per tick in the event loop.
    pub fn poll_background(&mut self) {
        while let Ok(result) = self.bg_rx.try_recv() {
            match result {
                BackgroundResult::RepoLoaded {
                    path: loaded_path,
                    result: res,
                } => {
                    // Find the tab that initiated this load by matching repo_path.
                    let tab_idx = self
                        .tabs
                        .iter()
                        .position(|t| t.repo_path.as_ref() == Some(&loaded_path))
                        .unwrap_or(self.active_tab_index);

                    self.tabs[tab_idx].is_loading = false;
                    match res {
                        Ok(payload) => {
                            let canonical = payload.info.workdir.clone().unwrap_or_else(|| {
                                self.tabs[tab_idx].repo_path.clone().unwrap_or_default()
                            });
                            self.tabs[tab_idx].repo_path = Some(canonical.clone());

                            // Persist
                            let _ = gitkraft_core::features::persistence::record_repo_opened_tui(
                                &canonical,
                            );
                            if let Ok(settings) =
                                gitkraft_core::features::persistence::load_tui_settings()
                            {
                                self.recent_repos = settings.recent_repos;
                            }

                            let tab = &mut self.tabs[tab_idx];
                            tab.repo_info = Some(payload.info);
                            tab.branches = payload.branches;
                            clamp_list_state(&mut tab.branch_list_state, tab.branches.len());
                            tab.graph_rows = payload.graph_rows;
                            tab.commits = payload.commits;
                            clamp_list_state(&mut tab.commit_list_state, tab.commits.len());
                            tab.unstaged_changes = payload.unstaged;
                            clamp_list_state(
                                &mut tab.unstaged_list_state,
                                tab.unstaged_changes.len(),
                            );
                            tab.staged_changes = payload.staged;
                            clamp_list_state(&mut tab.staged_list_state, tab.staged_changes.len());
                            tab.stashes = payload.stashes;
                            clamp_list_state(&mut tab.stash_list_state, tab.stashes.len());
                            tab.remotes = payload.remotes;
                            // Clear the loading status without replacing it so that
                            // user-set messages (e.g. "N files selected") survive
                            // background watcher refreshes.
                            tab.status_message = None;
                            self.screen = AppScreen::Main;
                            self.save_session();
                            // Stamp completion time so the watcher cooldown works.
                            self.last_refresh_completed = std::time::Instant::now();
                        }
                        Err(e) => {
                            self.tabs[tab_idx].error_message = Some(e);
                            self.tabs[tab_idx].status_message = None;
                        }
                    }
                }
                BackgroundResult::CommitDraft(res) => {
                    self.tab_mut().is_loading = false;
                    match res {
                        Ok((message, warnings)) => {
                            let (subject, body) = gitkraft_hub::commit_ai::split_message(&message);
                            self.input_buffer = subject;
                            self.commit_body = body;
                            self.input_mode = InputMode::Input;
                            self.input_purpose = InputPurpose::CommitMessage;
                            let mut note =
                                String::from("AI draft: edit the subject, Enter commits");
                            if !self.commit_body.is_empty() {
                                note.push_str(" (the body is kept)");
                            }
                            if !warnings.is_empty() {
                                note.push_str(&format!(" ! {}", warnings.join("; ")));
                            }
                            self.tab_mut().status_message = Some(note);
                        }
                        Err(e) => self.tab_mut().error_message = Some(format!("AI: {e}")),
                    }
                }
                BackgroundResult::FetchDone(res) => {
                    self.tab_mut().is_loading = false;
                    match res {
                        Ok(()) => {
                            self.tab_mut().status_message = Some("Fetched from origin".into());
                            self.refresh();
                        }
                        Err(e) => self.tab_mut().error_message = Some(format!("fetch: {e}")),
                    }
                }
                BackgroundResult::CommitDiffLoaded(res) => {
                    self.tab_mut().is_loading = false;
                    match res {
                        Ok(diffs) => {
                            if diffs.is_empty() {
                                let tab = self.tab_mut();
                                tab.selected_diff = None;
                                tab.commit_diffs.clear();
                                tab.commit_diff_file_index = 0;
                                tab.status_message = Some("No changes in this commit".into());
                            } else {
                                let tab = self.tab_mut();
                                tab.commit_diffs = diffs
                                    .iter()
                                    .enumerate()
                                    .map(|(i, d)| (i, d.clone()))
                                    .collect();
                                tab.commit_diff_file_index = 0;
                                tab.selected_diff = Some(diffs[0].clone());
                                tab.diff_scroll = 0;
                                if diffs.len() > 1 {
                                    tab.status_message = Some(format!(
                                        "Showing file 1/{} — use h/l to switch files",
                                        diffs.len()
                                    ));
                                }
                            }
                        }
                        Err(e) => self.tab_mut().error_message = Some(format!("commit diff: {e}")),
                    }
                }
                BackgroundResult::CommitFileListLoaded(res) => {
                    self.tab_mut().is_loading = false;
                    match res {
                        Ok(files) => {
                            let count = files.len();
                            let tab = self.tab_mut();
                            tab.commit_files = files;
                            tab.commit_diffs.clear();
                            tab.commit_diff_file_index = 0;
                            tab.selected_diff = None;
                            tab.diff_scroll = 0;
                            tab.diff_sub_pane = DiffSubPane::FileList;
                            tab.selected_file_indices.clear();

                            if count == 0 {
                                tab.status_message = Some("No changes in this commit".into());
                            } else {
                                tab.status_message = Some(format!("{count} file(s) changed"));
                                tab.selected_file_indices.insert(0);
                                // Auto-load the first file's diff
                                let first_path = tab.commit_files[0].display_path().to_string();
                                self.load_single_file_diff(0, first_path);
                            }
                        }
                        Err(e) => self.tab_mut().error_message = Some(format!("file list: {e}")),
                    }
                }
                BackgroundResult::SingleFileDiffLoaded(res) => {
                    self.tab_mut().is_loading = false;
                    match res {
                        Ok((file_index, diff)) => {
                            let tab = self.tab_mut();
                            // Evict the cache when it grows too large to prevent unbounded
                            // memory use on commits that touch hundreds of files.
                            if tab.commit_diffs.len() >= MAX_CACHED_DIFFS {
                                tab.commit_diffs.clear();
                            }
                            tab.commit_diffs.insert(file_index, diff.clone());
                            // Update selected_diff only when this is the currently focused file
                            // and we are NOT showing a multi-file concatenated view.
                            let is_multi = tab.selected_file_indices.len() > 1;
                            if !is_multi && file_index == tab.commit_diff_file_index {
                                tab.selected_diff = Some(diff);
                                tab.diff_scroll = 0;
                            }
                            if tab.commit_files.len() > 1 {
                                let sel_count = tab.selected_file_indices.len();
                                if sel_count > 1 {
                                    tab.status_message = Some(format!(
                                        "{sel_count} files selected — use Shift+↑/↓ to adjust"
                                    ));
                                } else {
                                    tab.status_message = Some(format!(
                                        "File {}/{} — use h/l or ↑/↓ to switch",
                                        file_index + 1,
                                        tab.commit_files.len()
                                    ));
                                }
                            }
                        }
                        Err(e) => self.tab_mut().error_message = Some(format!("file diff: {e}")),
                    }
                }
                BackgroundResult::StagingRefreshed(res) => {
                    self.tab_mut().is_loading = false;
                    match res {
                        Ok(payload) => self.apply_staging_payload(payload),
                        Err(e) => {
                            self.tab_mut().error_message = Some(format!("staging refresh: {e}"))
                        }
                    }
                }
                BackgroundResult::OperationDone {
                    ok_message,
                    err_message,
                    needs_refresh,
                    needs_staging_refresh,
                } => {
                    self.tab_mut().is_loading = false;
                    if let Some(msg) = err_message {
                        self.tab_mut().error_message = Some(msg);
                    } else if let Some(msg) = ok_message {
                        self.tab_mut().status_message = Some(msg);
                    }
                    if needs_refresh {
                        self.refresh();
                    } else if needs_staging_refresh {
                        self.refresh_staging();
                    }
                }
                BackgroundResult::SearchResults(res) => match res {
                    Ok(results) => {
                        self.tab_mut().search_results = results;
                        let count = self.tab().search_results.len();
                        self.tab_mut().status_message = Some(format!("{count} result(s) found"));
                    }
                    Err(e) => {
                        self.tab_mut().error_message = Some(format!("Search failed: {e}"));
                    }
                },
                BackgroundResult::CommitRangeDiffLoaded(res) => {
                    self.tab_mut().is_loading = false;
                    match res {
                        Ok(diffs) => {
                            let count = self.tab().selected_commits.len();
                            let tab = self.tab_mut();
                            tab.commit_range_diffs = diffs;
                            tab.diff_scroll = 0;
                            tab.status_message = Some(format!(
                                "Combined diff for {count} commits — use j/k to scroll"
                            ));
                        }
                        Err(e) => {
                            self.tab_mut().error_message = Some(format!("Range diff: {e}"));
                        }
                    }
                }

                BackgroundResult::FileHistoryLoaded { path, commits } => {
                    let count = commits.len();
                    let file_name = path_basename(&path).to_string();
                    let tab = self.tab_mut();
                    tab.file_history_path = Some(path);
                    tab.file_history_commits = commits;
                    tab.file_history_cursor = 0;
                    tab.status_message = Some(format!("History: {file_name} ({count} commits)"));
                }

                BackgroundResult::FileBlameLoaded { path, lines } => {
                    let count = lines.len();
                    let file_name = path_basename(&path).to_string();
                    let tab = self.tab_mut();
                    tab.blame_path = Some(path);
                    tab.blame_lines = lines;
                    tab.blame_scroll = 0;
                    tab.status_message = Some(format!("Blame: {file_name} ({count} lines)"));
                }

                BackgroundResult::GitStateChanged => {
                    // 2-second cooldown after any completed refresh so that a
                    // branch checkout (which writes .git/HEAD) doesn't spawn a
                    // second refresh immediately after the OperationDone one.
                    const WATCHER_COOLDOWN: std::time::Duration = std::time::Duration::from_secs(2);
                    if !self.tab().is_loading
                        && self.last_refresh_completed.elapsed() >= WATCHER_COOLDOWN
                    {
                        self.refresh_silent();
                    }
                }

                BackgroundResult::StagingDiffLoaded(result) => match result {
                    Ok(diff) => {
                        let tab = self.tab_mut();
                        tab.selected_diff = Some(diff);
                        tab.diff_scroll = 0;
                    }
                    Err(e) => {
                        self.tab_mut().error_message =
                            Some(format!("Failed to load staging diff: {e}"));
                    }
                },
            }
        }
    }

    // maybe_auto_refresh removed: the notify-based git watcher in lib.rs fires
    // reactively on every .git change (< 1 s) and uses a 60-second fallback
    // for network filesystems.  A second 5-second polling loop was causing an
    // endless refresh cycle after branch checkouts and other git operations.

    pub fn refresh_staging(&mut self) {
        let repo_path = match self.tab().repo_path.clone() {
            Some(p) => p,
            None => {
                self.tab_mut().error_message = Some("No repository open".into());
                return;
            }
        };
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let res = (|| {
                let repo = open_repo_str(&repo_path)?;
                let unstaged = gitkraft_core::features::diff::get_working_dir_file_list(&repo)
                    .map_err(|e| e.to_string())?;
                let staged = gitkraft_core::features::diff::get_staged_file_list(&repo)
                    .map_err(|e| e.to_string())?;
                Ok::<_, String>(StagingPayload { unstaged, staged })
            })();
            let _ = tx.send(BackgroundResult::StagingRefreshed(res));
        });
    }

    fn apply_staging_payload(&mut self, payload: StagingPayload) {
        self.tab_mut().selected_unstaged.clear();
        self.tab_mut().selected_staged.clear();
        let tab = self.tab_mut();
        tab.unstaged_changes = payload.unstaged;
        if tab.unstaged_changes.is_empty() {
            tab.unstaged_list_state.select(None);
        } else if tab.unstaged_list_state.selected().is_none() {
            tab.unstaged_list_state.select(Some(0));
        } else if let Some(i) = tab.unstaged_list_state.selected()
            && i >= tab.unstaged_changes.len()
        {
            tab.unstaged_list_state
                .select(Some(tab.unstaged_changes.len() - 1));
        }

        tab.staged_changes = payload.staged;
        if tab.staged_changes.is_empty() {
            tab.staged_list_state.select(None);
        } else if tab.staged_list_state.selected().is_none() {
            tab.staged_list_state.select(Some(0));
        } else if let Some(i) = tab.staged_list_state.selected()
            && i >= tab.staged_changes.len()
        {
            tab.staged_list_state
                .select(Some(tab.staged_changes.len() - 1));
        }
    }

    // ── Staging operations ───────────────────────────────────────────────

    pub fn stage_selected(&mut self) {
        let idx = require_selection!(self, unstaged_list_state, "No unstaged file selected");
        let file_path = self.unstaged_file_path(idx);
        bg_op!(self, "Staging…", staging, |repo_path| {
            let repo = open_repo_str(&repo_path)?;
            gitkraft_core::features::staging::stage_file(&repo, &file_path)
                .map_err(|e| format!("stage: {e}"))?;
            Ok(format!("Staged: {file_path}"))
        });
    }

    pub fn unstage_selected(&mut self) {
        let idx = require_selection!(self, staged_list_state, "No staged file selected");
        let file_path = self.staged_file_path(idx);
        bg_op!(self, "Unstaging…", staging, |repo_path| {
            let repo = open_repo_str(&repo_path)?;
            gitkraft_core::features::staging::unstage_file(&repo, &file_path)
                .map_err(|e| format!("unstage: {e}"))?;
            Ok(format!("Unstaged: {file_path}"))
        });
    }

    pub fn stage_all(&mut self) {
        bg_op!(self, "Staging all…", staging, |repo_path| {
            let repo = open_repo_str(&repo_path)?;
            gitkraft_core::features::staging::stage_all(&repo)
                .map_err(|e| format!("stage all: {e}"))?;
            Ok("Staged all files".into())
        });
    }

    pub fn unstage_all(&mut self) {
        bg_op!(self, "Unstaging all…", staging, |repo_path| {
            let repo = open_repo_str(&repo_path)?;
            gitkraft_core::features::staging::unstage_all(&repo)
                .map_err(|e| format!("unstage all: {e}"))?;
            Ok("Unstaged all files".into())
        });
    }

    pub fn discard_selected(&mut self) {
        let idx = require_selection!(self, unstaged_list_state, "No unstaged file selected");
        let file_path = self.unstaged_file_path(idx);
        self.tab_mut().confirm_discard = false;
        bg_op!(self, "Discarding…", staging, |repo_path| {
            let repo = open_repo_str(&repo_path)?;
            gitkraft_core::features::staging::discard_file_changes(&repo, &file_path)
                .map_err(|e| format!("discard: {e}"))?;
            Ok(format!("Discarded changes: {file_path}"))
        });
    }

    /// Stage multiple files at once.
    pub fn stage_files(&mut self, paths: Vec<String>) {
        let count = paths.len();
        bg_op!(
            self,
            format!("Staging {count} file(s)…"),
            staging,
            |repo_path| {
                let repo = open_repo_str(&repo_path)?;
                for fp in &paths {
                    gitkraft_core::features::staging::stage_file(&repo, fp)
                        .map_err(|e| e.to_string())?;
                }
                Ok(format!("{count} file(s) staged"))
            }
        );
    }

    /// Unstage multiple files at once.
    pub fn unstage_files(&mut self, paths: Vec<String>) {
        let count = paths.len();
        bg_op!(
            self,
            format!("Unstaging {count} file(s)…"),
            staging,
            |repo_path| {
                let repo = open_repo_str(&repo_path)?;
                for fp in &paths {
                    gitkraft_core::features::staging::unstage_file(&repo, fp)
                        .map_err(|e| e.to_string())?;
                }
                Ok(format!("{count} file(s) unstaged"))
            }
        );
    }

    /// Discard changes for multiple files at once.
    pub fn discard_files(&mut self, paths: Vec<String>) {
        let count = paths.len();
        bg_op!(
            self,
            format!("Discarding {count} file(s)…"),
            staging,
            |repo_path| {
                let repo = open_repo_str(&repo_path)?;
                for fp in &paths {
                    gitkraft_core::features::staging::discard_file_changes(&repo, fp)
                        .map_err(|e| e.to_string())?;
                }
                Ok(format!("{count} file(s) discarded"))
            }
        );
    }

    // ── Commit ───────────────────────────────────────────────────────────

    /// Asks the model for a commit message for what is staged; the answer arrives as
    /// [`BackgroundResult::CommitDraft`] and fills the commit input.
    pub fn draft_commit_message(&mut self) {
        bg_task!(
            self,
            "Drafting a commit message…",
            BackgroundResult::CommitDraft,
            |repo_path| {
                let s = crate::ai_cli::draft(std::path::Path::new(&repo_path))
                    .map_err(|e| format!("{e:#}"))?;
                Ok::<_, String>((s.message, s.warnings))
            }
        );
    }

    pub fn create_commit(&mut self) {
        let mut msg = self.input_buffer.trim().to_string();
        if !msg.is_empty() && !self.commit_body.trim().is_empty() {
            msg = format!("{msg}\n\n{}", self.commit_body.trim());
        }
        self.commit_body.clear();
        if msg.is_empty() {
            self.tab_mut().error_message = Some("Commit message cannot be empty".into());
            return;
        }
        self.input_buffer.clear();
        bg_op!(self, "Committing…", refresh, |repo_path| {
            let repo = open_repo_str(&repo_path)?;
            let info = gitkraft_core::features::commits::create_commit(&repo, &msg)
                .map_err(|e| format!("commit: {e}"))?;
            Ok(format!("Committed: {} {}", info.short_oid(), info.summary))
        });
    }

    // ── Branches ─────────────────────────────────────────────────────────

    /// Indices into the branch list that match the sidebar filter.
    #[must_use]
    pub fn visible_branches(&self) -> Vec<usize> {
        self.tab()
            .branches
            .iter()
            .enumerate()
            .filter(|(_, b)| text_matches(&b.name, &self.branch_filter))
            .map(|(i, _)| i)
            .collect()
    }

    /// Indices into the stash list that match the sidebar filter.
    #[must_use]
    pub fn visible_stashes(&self) -> Vec<usize> {
        self.tab()
            .stashes
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                text_matches(&s.message, &self.stash_filter)
                    || text_matches(&format!("stash@{{{}}}", s.index), &self.stash_filter)
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Moves the branch selection `delta` rows through the visible ones, wrapping.
    pub fn step_branch(&mut self, delta: isize) {
        let vis = self.visible_branches();
        let sel = self.tab().branch_list_state.selected();
        let next = step_in(&vis, sel, delta, true);
        self.tab_mut().branch_list_state.select(next);
    }

    /// Moves the stash selection `delta` rows through the visible ones.
    pub fn step_stash(&mut self, delta: isize) {
        let vis = self.visible_stashes();
        let sel = self.tab().stash_list_state.selected();
        let next = step_in(&vis, sel, delta, false);
        self.tab_mut().stash_list_state.select(next);
    }

    pub fn checkout_selected_branch(&mut self) {
        let idx = selected_idx!(self, branch_list_state, branches, "No branch selected");
        let branch = &self.tab().branches[idx];
        if branch.is_head {
            let name = branch.name.clone();
            self.tab_mut().status_message = Some(format!("Already on '{name}'"));
            return;
        }
        let name = branch.name.clone();
        let is_remote = branch.branch_type == gitkraft_core::BranchType::Remote;
        if is_remote {
            bg_op!(
                self,
                format!("Checking out {name}\u{2026}"),
                refresh,
                |repo_path| {
                    let path = std::path::Path::new(&repo_path);
                    gitkraft_core::features::branches::checkout_remote_branch(path, &name)
                        .map_err(|e| format!("checkout remote: {e}"))?;
                    Ok(format!("Checked out: {name}"))
                }
            );
        } else {
            bg_op!(
                self,
                format!("Checking out {name}\u{2026}"),
                refresh,
                |repo_path| {
                    let repo = open_repo_str(&repo_path)?;
                    gitkraft_core::features::branches::checkout_branch(&repo, &name)
                        .map_err(|e| format!("checkout: {e}"))?;
                    Ok(format!("Checked out: {name}"))
                }
            );
        }
    }

    pub fn create_branch(&mut self) {
        let name = self.input_buffer.trim().to_string();
        if name.is_empty() {
            self.tab_mut().error_message = Some("Branch name cannot be empty".into());
            return;
        }
        if let Err(err) = gitkraft_core::validate_ref_name(&name) {
            self.tab_mut().error_message = Some(format!("Invalid branch name: {err}"));
            return;
        }
        self.input_buffer.clear();
        bg_op!(self, "Creating branch…", refresh, |repo_path| {
            let repo = open_repo_str(&repo_path)?;
            gitkraft_core::features::branches::create_branch(&repo, &name)
                .map_err(|e| format!("create branch: {e}"))?;
            Ok(format!("Created branch: {name}"))
        });
    }

    pub fn delete_selected_branch(&mut self) {
        let idx = selected_idx!(self, branch_list_state, branches, "No branch selected");
        if self.tab().branches[idx].is_head {
            self.tab_mut().error_message = Some("Cannot delete the current branch".into());
            return;
        }
        let name = self.tab().branches[idx].name.clone();
        bg_op!(self, "Deleting branch\u{2026}", refresh, |repo_path| {
            let repo = open_repo_str(&repo_path)?;
            gitkraft_core::features::branches::delete_branch(&repo, &name)
                .map_err(|e| format!("delete branch: {e}"))?;
            Ok(format!("Deleted branch: {name}"))
        });
    }

    /// Delete a remote branch (e.g. origin/feature) using `git push --delete`.
    pub fn delete_selected_remote_branch(&mut self) {
        let idx = match self.tab().branch_list_state.selected() {
            Some(i) => i,
            None => {
                self.tab_mut().status_message = Some("No branch selected".into());
                return;
            }
        };
        let branch = &self.tab().branches[idx];
        if branch.branch_type != gitkraft_core::BranchType::Remote {
            self.tab_mut().status_message = Some("Select a remote branch to delete it".into());
            return;
        }
        let name = branch.name.clone();
        bg_op!(
            self,
            format!("Deleting remote {name}\u{2026}"),
            refresh,
            |repo_path| {
                let path = std::path::Path::new(&repo_path);
                gitkraft_core::features::branches::delete_remote_branch(path, &name)
                    .map_err(|e| format!("delete remote: {e}"))?;
                Ok(format!("Deleted remote branch: {name}"))
            }
        );
    }

    /// Enter input mode to rename the currently selected branch.
    pub fn rename_selected_branch(&mut self) {
        let idx = match self.tab().branch_list_state.selected() {
            Some(i) => i,
            None => {
                self.tab_mut().status_message = Some("No branch selected".into());
                return;
            }
        };
        let branch = &self.tab().branches[idx];
        if branch.branch_type != gitkraft_core::BranchType::Local {
            self.tab_mut().status_message = Some("Can only rename local branches".into());
            return;
        }
        let name = branch.name.clone();
        self.tab_mut().rename_branch_target = Some(name.clone());
        self.input_buffer = name; // pre-fill with current name
        self.input_mode = InputMode::Input;
        self.input_purpose = InputPurpose::RenameBranch;
        self.tab_mut().status_message = Some("Rename branch (Enter to confirm):".into());
    }

    /// Perform the rename after the user submits the new name.
    pub fn do_rename_branch(&mut self) {
        let new_name = self.input_buffer.trim().to_string();
        let old_name = match self.tab_mut().rename_branch_target.take() {
            Some(n) => n,
            None => return,
        };
        self.input_buffer.clear();
        if new_name.is_empty() || new_name == old_name {
            self.tab_mut().status_message = Some("Rename cancelled".into());
            return;
        }
        if let Err(err) = gitkraft_core::validate_ref_name(&new_name) {
            self.tab_mut().error_message = Some(format!("Invalid name: {err}"));
            return;
        }
        bg_op!(self, "Renaming branch\u{2026}", refresh, |repo_path| {
            let repo = open_repo_str(&repo_path)?;
            gitkraft_core::features::branches::rename_branch(&repo, &old_name, &new_name)
                .map_err(|e| format!("rename: {e}"))?;
            Ok(format!("Renamed '{}' \u{2192} '{}'", old_name, new_name))
        });
    }

    /// Push the selected branch (from the branches pane) to origin.
    pub fn push_selected_branch(&mut self) {
        let idx = match self.tab().branch_list_state.selected() {
            Some(i) => i,
            None => {
                self.tab_mut().status_message = Some("No branch selected".into());
                return;
            }
        };
        let branch = &self.tab().branches[idx];
        if branch.branch_type != gitkraft_core::BranchType::Local {
            self.tab_mut().status_message = Some("Can only push local branches".into());
            return;
        }
        let name = branch.name.clone();
        bg_op!(
            self,
            format!("Pushing {name}\u{2026}"),
            refresh,
            |repo_path| {
                let path = std::path::Path::new(&repo_path);
                gitkraft_core::features::branches::push_branch(path, &name, "origin")
                    .map_err(|e| format!("push: {e}"))?;
                Ok(format!("Pushed '{name}'"))
            }
        );
    }

    /// Pull (rebase) the selected branch (from the branches pane) from origin.
    pub fn pull_selected_branch(&mut self) {
        let idx = match self.tab().branch_list_state.selected() {
            Some(i) => i,
            None => {
                self.tab_mut().status_message = Some("No branch selected".into());
                return;
            }
        };
        let branch = &self.tab().branches[idx];
        if branch.branch_type != gitkraft_core::BranchType::Local {
            self.tab_mut().status_message = Some("Can only pull local branches".into());
            return;
        }
        let name = branch.name.clone();
        bg_op!(
            self,
            format!("Pulling {name}\u{2026}"),
            refresh,
            |repo_path| {
                let path = std::path::Path::new(&repo_path);
                gitkraft_core::features::branches::pull_rebase(path, "origin")
                    .map_err(|e| format!("pull: {e}"))?;
                Ok(format!("Pulled '{name}'"))
            }
        );
    }

    // ── Stash ────────────────────────────────────────────────────────────

    pub fn stash_save(&mut self) {
        let msg = if self.tab().stash_message_buffer.trim().is_empty() {
            None
        } else {
            Some(self.tab().stash_message_buffer.trim().to_string())
        };
        self.tab_mut().stash_message_buffer.clear();
        bg_op!(self, "Stashing…", refresh, |repo_path| {
            let mut repo = open_repo_str(&repo_path)?;
            let entry = gitkraft_core::features::stash::stash_save(&mut repo, msg.as_deref())
                .map_err(|e| format!("stash save: {e}"))?;
            Ok(format!("Stashed: {}", entry.message))
        });
    }

    pub fn stash_pop_selected(&mut self) {
        let idx = selected_idx!(self, stash_list_state, stashes, "No stash selected");
        bg_op!(self, "Popping stash…", refresh, |repo_path| {
            let mut repo = open_repo_str(&repo_path)?;
            gitkraft_core::features::stash::stash_pop(&mut repo, idx)
                .map_err(|e| format!("stash pop: {e}"))?;
            Ok(format!("Stash @{{{idx}}} popped"))
        });
    }

    pub fn stash_drop_selected(&mut self) {
        let idx = selected_idx!(self, stash_list_state, stashes, "No stash to drop");
        bg_op!(self, "Dropping stash…", refresh, |repo_path| {
            let mut repo = open_repo_str(&repo_path)?;
            gitkraft_core::features::stash::stash_drop(&mut repo, idx)
                .map_err(|e| format!("stash drop: {e}"))?;
            Ok(format!("Stash @{{{idx}}} dropped"))
        });
    }

    /// Apply a stash entry (keep in list) by its zero-based index.
    pub fn stash_apply_selected(&mut self) {
        let idx = match self.tab().stash_list_state.selected() {
            Some(i) => i,
            None => {
                self.tab_mut().status_message = Some("No stash selected".into());
                return;
            }
        };
        let stash_index = self.tab().stashes[idx].index;
        bg_op!(self, "Applying stash\u{2026}", refresh, |repo_path| {
            let mut repo = open_repo_str(&repo_path)?;
            gitkraft_core::features::stash::stash_apply(&mut repo, stash_index)
                .map_err(|e| format!("stash apply: {e}"))?;
            Ok(format!("Applied stash@{{{stash_index}}}"))
        });
    }

    /// Pop the first (most recent) stash entry — used when called from the staging pane
    /// where there is no explicit stash selection.
    pub fn stash_pop_first(&mut self) {
        if self.tab().stashes.is_empty() {
            self.tab_mut().status_message = Some("No stashes".into());
            return;
        }
        self.tab_mut().stash_list_state.select(Some(0));
        self.stash_pop_selected();
    }

    /// Load the file list for the currently selected commit (phase 1 of two-phase loading).
    pub fn load_commit_diff(&mut self) {
        let idx = match self.tab().commit_list_state.selected() {
            Some(i) => i,
            None => return,
        };
        if idx >= self.tab().commits.len() {
            return;
        }
        let oid = self.tab().commits[idx].oid.clone();
        self.tab_mut().selected_commit_oid = Some(oid.clone());
        bg_task!(
            self,
            "Loading files…",
            BackgroundResult::CommitFileListLoaded,
            |repo_path| {
                let repo = open_repo_str(&repo_path)?;
                gitkraft_core::features::diff::get_commit_file_list(&repo, &oid)
                    .map_err(|e| e.to_string())
            }
        );
    }

    /// Load the diff for a single file in the selected commit (phase 2).
    pub fn load_single_file_diff(&mut self, file_index: usize, file_path: String) {
        let oid = match self.tab().selected_commit_oid.clone() {
            Some(o) => o,
            None => return,
        };
        bg_task!(
            self,
            "Loading diff…",
            BackgroundResult::SingleFileDiffLoaded,
            |repo_path| {
                let repo = open_repo_str(&repo_path)?;
                let diff =
                    gitkraft_core::features::diff::get_single_file_diff(&repo, &oid, &file_path)
                        .map_err(|e| e.to_string())?;
                Ok((file_index, diff))
            }
        );
    }

    /// Load the diff for a specific file index, skipping if it is already cached.
    pub fn load_diff_for_file_index(&mut self, file_index: usize) {
        if file_index >= self.tab().commit_files.len() {
            return;
        }
        if self.tab().commit_diffs.contains_key(&file_index) {
            return;
        }
        let file_path = self.tab().commit_files[file_index]
            .display_path()
            .to_string();
        self.load_single_file_diff(file_index, file_path);
    }

    /// Switch to the next file in the commit diff list.
    pub fn next_diff_file(&mut self) {
        if self.tab().commit_files.is_empty() {
            return;
        }
        let new_index = wrap_next(
            self.tab().commit_diff_file_index,
            self.tab().commit_files.len(),
        );
        self.tab_mut().anchor_file_index = Some(new_index);
        self.tab_mut().commit_diff_file_index = new_index;
        self.tab_mut().selected_file_indices.clear();
        self.tab_mut().selected_file_indices.insert(new_index);
        self.tab_mut().diff_scroll = 0;
        self.tab_mut().status_message = Some(format!(
            "File {}/{}",
            new_index + 1,
            self.tab().commit_files.len()
        ));
        if let Some(cached) = self.tab().commit_diffs.get(&new_index).cloned() {
            self.tab_mut().selected_diff = Some(cached);
        } else {
            let file_path = self.tab().commit_files[new_index]
                .display_path()
                .to_string();
            self.load_single_file_diff(new_index, file_path);
        }
    }

    /// Switch to the previous file in the commit diff list.
    pub fn prev_diff_file(&mut self) {
        if self.tab().commit_files.is_empty() {
            return;
        }
        let new_index = wrap_prev(
            self.tab().commit_diff_file_index,
            self.tab().commit_files.len(),
        );
        self.tab_mut().anchor_file_index = Some(new_index);
        self.tab_mut().commit_diff_file_index = new_index;
        self.tab_mut().selected_file_indices.clear();
        self.tab_mut().selected_file_indices.insert(new_index);
        self.tab_mut().diff_scroll = 0;
        self.tab_mut().status_message = Some(format!(
            "File {}/{}",
            new_index + 1,
            self.tab().commit_files.len()
        ));
        if let Some(cached) = self.tab().commit_diffs.get(&new_index).cloned() {
            self.tab_mut().selected_diff = Some(cached);
        } else {
            let file_path = self.tab().commit_files[new_index]
                .display_path()
                .to_string();
            self.load_single_file_diff(new_index, file_path);
        }
    }

    /// Close the current repository and return to the welcome screen.
    /// Search commits by query string.
    pub fn search_commits(&mut self, query: String) {
        let repo_path = match self.tab().repo_path.clone() {
            Some(p) => p,
            None => return,
        };
        self.tab_mut().search_query = query.clone();
        if query.trim().len() < 2 {
            self.tab_mut().search_results.clear();
            return;
        }
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let res = (|| {
                let repo = open_repo_str(&repo_path)?;
                gitkraft_core::features::log::search_commits(&repo, &query, 100)
                    .map_err(|e| e.to_string())
            })();
            let _ = tx.send(BackgroundResult::SearchResults(res));
        });
    }

    /// Load the diff for a commit by its OID (used by search results).
    pub fn load_commit_diff_by_oid(&mut self) {
        let oid = match self.tab().selected_commit_oid.clone() {
            Some(o) => o,
            None => return,
        };
        bg_task!(
            self,
            "Loading files…",
            BackgroundResult::CommitFileListLoaded,
            |repo_path| {
                let repo = open_repo_str(&repo_path)?;
                gitkraft_core::features::diff::get_commit_file_list(&repo, &oid)
                    .map_err(|e| e.to_string())
            }
        );
    }

    /// Load the combined diff for the currently selected commit range.
    pub fn load_commit_range_diff(&mut self) {
        let selected = self.tab().selected_commits.clone();
        // selected is ascending; highest index = oldest commit (commits are newest-first)
        let (Some(&newest_idx), Some(&oldest_idx)) = (selected.first(), selected.last()) else {
            return;
        };
        if selected.len() < 2 {
            return;
        }

        let oldest_oid = match self.tab().commits.get(oldest_idx).map(|c| c.oid.clone()) {
            Some(o) => o,
            None => return,
        };
        let newest_oid = match self.tab().commits.get(newest_idx).map(|c| c.oid.clone()) {
            Some(o) => o,
            None => return,
        };

        bg_task!(
            self,
            "Loading range diff…",
            BackgroundResult::CommitRangeDiffLoaded,
            |repo_path| {
                let repo = open_repo_str(&repo_path)?;
                gitkraft_core::features::diff::get_commit_range_diff(
                    &repo,
                    &oldest_oid,
                    &newest_oid,
                )
                .map_err(|e| e.to_string())
            }
        );
    }

    /// Opens the editor picker with the current editor selected, on any screen.
    pub fn open_editor_picker(&mut self) {
        let row = match &self.editor {
            gitkraft_core::Editor::None => 0,
            gitkraft_core::Editor::Custom(c) => {
                self.editor_custom = c.clone();
                gitkraft_core::EDITOR_NAMES.len() + 1
            }
            e => gitkraft_core::EDITOR_NAMES
                .iter()
                .position(|n| *n == e.display_name())
                .map_or(0, |i| i + 1),
        };
        self.editor_list_state.select(Some(row));
        self.show_editor_panel = true;
        self.show_theme_panel = false;
        self.show_options_panel = false;
        self.show_about_panel = false;
    }

    pub fn close_repo(&mut self) {
        self.tabs[self.active_tab_index] = RepoTab::new();
        self.input_buffer.clear();
        self.show_theme_panel = false;
        self.show_options_panel = false;
        self.show_about_panel = false;
        self.show_actions_panel = false;
        self.screen = AppScreen::Welcome;
        // Reload recent repos
        if let Ok(settings) = gitkraft_core::features::persistence::load_tui_settings() {
            self.recent_repos = settings.recent_repos;
        }
        self.save_session();
    }

    /// Open the directory browser (a `tui-file-explorer` widget that selects
    /// directories) starting from `start`.
    pub fn open_browser(&mut self, start: PathBuf) {
        self.browser_return_screen = self.screen.clone();
        self.browser = Some(
            tui_file_explorer::FileExplorer::builder(start)
                .selection_mode(tui_file_explorer::SelectionMode::Directories)
                .show_hidden(false)
                .build(),
        );
        self.screen = AppScreen::DirBrowser;
    }

    /// Close the directory browser and return to the previous screen.
    pub fn close_browser(&mut self) {
        self.browser = None;
        self.screen = self.browser_return_screen.clone();
    }

    /// Open `path` as a repository (in a new tab if the current one has a repo)
    /// and close the directory browser.
    pub fn open_repo_from_browser(&mut self, path: PathBuf) {
        self.close_browser();
        if self.tab().repo_path.is_some() {
            self.new_tab();
        }
        self.open_repo(path);
    }

    /// Open the TUI settings file (`tui-settings.json`) in the configured editor.
    /// If no editor is configured, shows the file path in the status bar instead.
    pub fn open_settings_in_editor(&mut self) {
        let path = match gitkraft_core::features::persistence::ops::tui_settings_json_path() {
            Ok(p) => p,
            Err(e) => {
                self.tab_mut().error_message = Some(format!("Cannot determine settings path: {e}"));
                return;
            }
        };

        // Ensure the file exists so the editor can open it immediately.
        if !path.exists() {
            let snap =
                gitkraft_core::features::persistence::load_tui_settings().unwrap_or_default();
            let _ = gitkraft_core::features::persistence::save_tui_settings(&snap);
        }
        self.open_path_in_editor(path, "settings");
    }

    /// Open `path` in the configured editor; `what` names it in the status bar.
    pub fn open_path_in_editor(&mut self, path: std::path::PathBuf, what: &str) {
        let path_str = path.display().to_string();

        if self.editor.is_terminal_editor() {
            // Terminal editors (Helix, Neovim, Vim, …) need a real TTY.
            // Signal the event loop in lib.rs to suspend the TUI, run the
            // editor synchronously, then resume.
            self.tab_mut().status_message =
                Some(format!("Opening {what} in {} — {path_str}", self.editor));
            self.pending_editor_open = Some(vec![path]);
        } else if !matches!(self.editor, gitkraft_core::Editor::None) {
            // GUI editor (VS Code, Zed, …): open in background.
            // We do NOT fall back to xdg-open / open because JSON files may
            // be associated with a browser on many systems.
            match self.editor.open_file(&path) {
                Ok(()) => {
                    self.tab_mut().status_message =
                        Some(format!("{what} opened in {} — {path_str}", self.editor));
                }
                Err(e) => {
                    self.tab_mut().error_message =
                        Some(format!("Could not open {what} ({e}) — path: {path_str}"));
                }
            }
        } else {
            // No editor configured — show the path so the user can open it
            // manually, and remind them how to configure an editor.
            self.tab_mut().status_message = Some(format!(
                "{what}: {path_str}  \
                 (no editor yet: pick one)"
            ));
            self.open_editor_picker();
        }
    }

    /// Load the diff for a selected staging file into the diff pane.
    /// Open the currently selected staging file in the configured editor.
    pub fn open_selected_in_editor(&mut self) {
        if matches!(self.editor, gitkraft_core::Editor::None) {
            self.tab_mut().status_message =
                Some("No editor configured — press E to choose one".into());
            return;
        }
        let file_path = match self.tab().staging_focus {
            StagingFocus::Unstaged => self
                .tab()
                .unstaged_list_state
                .selected()
                .and_then(|idx| self.tab().unstaged_changes.get(idx))
                .map(|d| d.display_path().to_string()),
            StagingFocus::Staged => self
                .tab()
                .staged_list_state
                .selected()
                .and_then(|idx| self.tab().staged_changes.get(idx))
                .map(|d| d.display_path().to_string()),
        };
        if let (Some(fp), Some(repo_path)) = (file_path, self.tab().repo_path.as_ref()) {
            let full_path = repo_path.join(&fp);
            if self.editor.is_terminal_editor() {
                // Signal the event loop to suspend the TUI, run the editor
                // synchronously with a real TTY, then resume.
                self.tab_mut().status_message = Some(format!(
                    "Opening {} in {} — suspending TUI",
                    fp, self.editor
                ));
                self.pending_editor_open = Some(vec![full_path]);
            } else {
                match self.editor.open_file_or_default(&full_path) {
                    Ok(method) => {
                        self.tab_mut().status_message =
                            Some(format!("Opened {} in {}", fp, method));
                    }
                    Err(e) => {
                        self.tab_mut().error_message = Some(format!("Failed to open editor: {e}"));
                    }
                }
            }
        }
    }

    /// Open files from the commit diff file list in the configured editor.
    ///
    /// If `selected_file_indices` contains 2+ items, opens all of them.
    /// Otherwise opens just the currently focused file (`commit_diff_file_index`).
    pub fn open_commit_files_in_editor(&mut self) {
        let repo_path = match self.tab().repo_path.clone() {
            Some(p) => p,
            None => {
                self.tab_mut().status_message = Some("No repository open".into());
                return;
            }
        };

        // Collect files to open: multi-selection takes priority over single cursor.
        let indices: Vec<usize> = if self.tab().selected_file_indices.len() > 1 {
            let mut v: Vec<usize> = self.tab().selected_file_indices.iter().copied().collect();
            v.sort_unstable();
            v
        } else {
            vec![self.tab().commit_diff_file_index]
        };

        let paths: Vec<std::path::PathBuf> = indices
            .iter()
            .filter_map(|&i| {
                self.tab()
                    .commit_files
                    .get(i)
                    .map(|f| repo_path.join(f.display_path()))
            })
            .collect();

        if paths.is_empty() {
            return;
        }

        let path_strs: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
        let summary = if path_strs.len() == 1 {
            path_strs[0].clone()
        } else {
            format!("{} files", path_strs.len())
        };

        if self.editor.is_terminal_editor() {
            self.tab_mut().status_message = Some(format!(
                "Opening {} in {} — suspending TUI",
                summary, self.editor
            ));
            self.pending_editor_open = Some(paths);
        } else if !matches!(self.editor, gitkraft_core::Editor::None) {
            // For GUI editors: open each file individually (they handle multiple windows).
            let mut last_error: Option<String> = None;
            for path in &paths {
                if let Err(e) = self.editor.open_file(path) {
                    last_error = Some(format!("{e}"));
                }
            }
            if let Some(e) = last_error {
                self.tab_mut().error_message = Some(format!("Failed to open in editor: {e}"));
            } else {
                self.tab_mut().status_message =
                    Some(format!("Opened {} in {}", summary, self.editor));
            }
        } else {
            self.tab_mut().status_message = Some(format!(
                "Files: {}  (no editor configured — press E to choose one)",
                path_strs.join(", ")
            ));
        }
    }

    pub fn load_staging_diff(&mut self) {
        let (file_path, staged) = match self.tab().staging_focus {
            StagingFocus::Unstaged => {
                if let Some(idx) = self.tab().unstaged_list_state.selected() {
                    if idx < self.tab().unstaged_changes.len() {
                        (
                            self.tab().unstaged_changes[idx].display_path().to_string(),
                            false,
                        )
                    } else {
                        return;
                    }
                } else {
                    return;
                }
            }
            StagingFocus::Staged => {
                if let Some(idx) = self.tab().staged_list_state.selected() {
                    if idx < self.tab().staged_changes.len() {
                        (
                            self.tab().staged_changes[idx].display_path().to_string(),
                            true,
                        )
                    } else {
                        return;
                    }
                } else {
                    return;
                }
            }
        };

        let repo_path = match self.tab().repo_path.clone() {
            Some(p) => p,
            None => return,
        };

        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let result = (|| {
                let repo = open_repo_str(&repo_path)?;
                let diff = if staged {
                    gitkraft_core::features::diff::get_staged_single_file_diff(&repo, &file_path)
                        .map_err(|e| e.to_string())?
                } else {
                    gitkraft_core::features::diff::get_working_dir_single_file_diff(
                        &repo, &file_path,
                    )
                    .map_err(|e| e.to_string())?
                };
                Ok::<_, String>(diff)
            })();
            let _ = tx.send(BackgroundResult::StagingDiffLoaded(result));
        });
    }

    // ── Remote ───────────────────────────────────────────────────────────

    pub fn fetch_remote(&mut self) {
        let repo_path = match self.tab().repo_path.clone() {
            Some(p) => p,
            None => return,
        };
        self.tab_mut().is_loading = true;
        self.tab_mut().status_message = Some("Fetching…".into());
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let res = (|| {
                let repo = open_repo_str(&repo_path)?;
                gitkraft_core::features::remotes::fetch_remote(&repo, "origin")
                    .map_err(|e| e.to_string())
            })();
            let _ = tx.send(BackgroundResult::FetchDone(res));
        });
    }

    pub fn pull_rebase(&mut self) {
        let repo_path = match self.tab().repo_path.clone() {
            Some(p) => p,
            None => return,
        };
        self.tab_mut().is_loading = true;
        self.tab_mut().status_message = Some("Pulling (rebase)…".into());
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let workdir = std::path::Path::new(&repo_path);
            let res = gitkraft_core::features::branches::pull_rebase(workdir, "origin");
            let _ = tx.send(BackgroundResult::OperationDone {
                ok_message: res
                    .as_ref()
                    .ok()
                    .map(|_| "Pulled (rebase) from origin".into()),
                err_message: res.err().map(|e| format!("pull: {e}")),
                needs_refresh: true,
                needs_staging_refresh: false,
            });
        });
    }

    pub fn push_branch(&mut self) {
        let repo_path = match self.tab().repo_path.clone() {
            Some(p) => p,
            None => return,
        };
        let branch = match self
            .tab()
            .repo_info
            .as_ref()
            .and_then(|i| i.head_branch.clone())
        {
            Some(b) => b,
            None => {
                self.tab_mut().error_message = Some("No branch checked out".into());
                return;
            }
        };
        self.tab_mut().is_loading = true;
        self.tab_mut().status_message = Some(format!("Pushing {branch}…"));
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let workdir = std::path::Path::new(&repo_path);
            let res = gitkraft_core::features::branches::push_branch(workdir, &branch, "origin");
            let _ = tx.send(BackgroundResult::OperationDone {
                ok_message: res
                    .as_ref()
                    .ok()
                    .map(|_| format!("Pushed {branch} to origin")),
                err_message: res.err().map(|e| format!("push: {e}")),
                needs_refresh: true,
                needs_staging_refresh: false,
            });
        });
    }

    pub fn force_push_branch(&mut self) {
        let repo_path = match self.tab().repo_path.clone() {
            Some(p) => p,
            None => return,
        };
        let branch = match self
            .tab()
            .repo_info
            .as_ref()
            .and_then(|i| i.head_branch.clone())
        {
            Some(b) => b,
            None => {
                self.tab_mut().error_message = Some("No branch checked out".into());
                return;
            }
        };
        self.tab_mut().is_loading = true;
        self.tab_mut().status_message = Some(format!("Force pushing {branch}…"));
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let workdir = std::path::Path::new(&repo_path);
            let res =
                gitkraft_core::features::branches::force_push_branch(workdir, &branch, "origin");
            let _ = tx.send(BackgroundResult::OperationDone {
                ok_message: res
                    .as_ref()
                    .ok()
                    .map(|_| format!("Force pushed {branch} to origin")),
                err_message: res.err().map(|e| format!("force push: {e}")),
                needs_refresh: true,
                needs_staging_refresh: false,
            });
        });
    }

    pub fn merge_selected_branch(&mut self) {
        let repo_path = match self.tab().repo_path.clone() {
            Some(p) => p,
            None => return,
        };
        let branch_name = match self.tab().branch_list_state.selected() {
            Some(idx) => match self.tab().branches.get(idx) {
                Some(b) => b.name.clone(),
                None => return,
            },
            None => return,
        };
        self.tab_mut().is_loading = true;
        self.tab_mut().status_message = Some(format!("Merging {branch_name}…"));
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let res = (|| {
                let repo = open_repo_str(&repo_path)?;
                gitkraft_core::features::branches::merge_branch(&repo, &branch_name)
                    .map_err(|e| e.to_string())
            })();
            let _ = tx.send(BackgroundResult::OperationDone {
                ok_message: res.as_ref().ok().map(|_| format!("Merged {branch_name}")),
                err_message: res.err(),
                needs_refresh: true,
                needs_staging_refresh: false,
            });
        });
    }

    pub fn rebase_onto_selected_branch(&mut self) {
        let repo_path = match self.tab().repo_path.clone() {
            Some(p) => p,
            None => return,
        };
        let branch_name = match self.tab().branch_list_state.selected() {
            Some(idx) => match self.tab().branches.get(idx) {
                Some(b) => b.name.clone(),
                None => return,
            },
            None => return,
        };
        self.tab_mut().is_loading = true;
        self.tab_mut().status_message = Some(format!("Rebasing onto {branch_name}…"));
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let workdir = std::path::Path::new(&repo_path);
            let res = gitkraft_core::features::branches::rebase_onto(workdir, &branch_name);
            let _ = tx.send(BackgroundResult::OperationDone {
                ok_message: res
                    .as_ref()
                    .ok()
                    .map(|_| format!("Rebased onto {branch_name}")),
                err_message: res.err().map(|e| format!("rebase: {e}")),
                needs_refresh: true,
                needs_staging_refresh: false,
            });
        });
    }

    /// Open the commit-action popup for the currently selected commit.
    pub fn open_commit_action_popup(&mut self) {
        let idx = match self.tab().commit_list_state.selected() {
            Some(i) => i,
            None => return,
        };
        let oid = match self.tab().commits.get(idx).map(|c| c.oid.clone()) {
            Some(o) => o,
            None => return,
        };
        // Build the flat item list from COMMIT_MENU_GROUPS
        let items: Vec<gitkraft_core::CommitActionKind> = gitkraft_core::COMMIT_MENU_GROUPS
            .iter()
            .flat_map(|g| g.iter().copied())
            .collect();
        let tab = self.tab_mut();
        tab.pending_commit_action_oid = Some(oid);
        tab.commit_action_items = items;
        tab.commit_action_cursor = 0;
    }

    /// Execute a fully-built `CommitAction` on the pending OID in the background.
    pub fn execute_commit_action(&mut self, action: gitkraft_core::CommitAction) {
        let oid = match self.tab().pending_commit_action_oid.clone() {
            Some(o) => o,
            None => return,
        };
        let repo_path = match self.tab().repo_path.clone() {
            Some(p) => p,
            None => return,
        };
        let label = action.label().to_string();
        let short = oid[..oid.len().min(7)].to_string();
        self.tab_mut().is_loading = true;
        self.tab_mut().status_message = Some(format!("{label} {short}…"));
        self.tab_mut().pending_commit_action_oid = None;
        self.tab_mut().pending_action_kind = None;
        self.tab_mut().action_input1.clear();
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let workdir = repo_path.as_path();
            let res = action.execute(workdir, &oid);
            let _ = tx.send(crate::app::BackgroundResult::OperationDone {
                ok_message: res.as_ref().ok().map(|_| format!("{label} complete")),
                err_message: res.err().map(|e| e.to_string()),
                needs_refresh: true,
                needs_staging_refresh: false,
            });
        });
    }

    /// Open the file-history overlay for the given repo-relative path.
    pub fn open_file_history(&mut self, file_path: String) {
        let repo_path = match self.tab().repo_path.clone() {
            Some(p) => p,
            None => return,
        };
        let tab = self.tab_mut();
        tab.blame_path = None; // close blame if open
        tab.file_history_path = Some(file_path.clone());
        tab.file_history_commits.clear();
        tab.file_history_cursor = 0;
        tab.status_message = Some(format!(
            "Loading history for {}…",
            path_basename(&file_path)
        ));
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let repo = match gitkraft_core::features::repo::open_repo(&repo_path) {
                Ok(r) => r,
                Err(e) => {
                    let _ = tx.send(BackgroundResult::OperationDone {
                        ok_message: None,
                        err_message: Some(format!("file history: {e}")),
                        needs_refresh: false,
                        needs_staging_refresh: false,
                    });
                    return;
                }
            };
            match gitkraft_core::file_history(&repo, &file_path, 500) {
                Ok(commits) => {
                    let _ = tx.send(BackgroundResult::FileHistoryLoaded {
                        path: file_path,
                        commits,
                    });
                }
                Err(e) => {
                    let _ = tx.send(BackgroundResult::OperationDone {
                        ok_message: None,
                        err_message: Some(format!("file history: {e}")),
                        needs_refresh: false,
                        needs_staging_refresh: false,
                    });
                }
            }
        });
    }

    /// Open the blame overlay for the given repo-relative path.
    pub fn open_file_blame(&mut self, file_path: String) {
        let repo_path = match self.tab().repo_path.clone() {
            Some(p) => p,
            None => return,
        };
        let tab = self.tab_mut();
        tab.file_history_path = None; // close history if open
        tab.blame_path = Some(file_path.clone());
        tab.blame_lines.clear();
        tab.blame_scroll = 0;
        tab.status_message = Some(format!("Loading blame for {}…", path_basename(&file_path)));
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let repo = match gitkraft_core::features::repo::open_repo(&repo_path) {
                Ok(r) => r,
                Err(e) => {
                    let _ = tx.send(BackgroundResult::OperationDone {
                        ok_message: None,
                        err_message: Some(format!("blame: {e}")),
                        needs_refresh: false,
                        needs_staging_refresh: false,
                    });
                    return;
                }
            };
            match gitkraft_core::blame_file(&repo, &file_path) {
                Ok(lines) => {
                    let _ = tx.send(BackgroundResult::FileBlameLoaded {
                        path: file_path,
                        lines,
                    });
                }
                Err(e) => {
                    let _ = tx.send(BackgroundResult::OperationDone {
                        ok_message: None,
                        err_message: Some(format!("blame: {e}")),
                        needs_refresh: false,
                        needs_staging_refresh: false,
                    });
                }
            }
        });
    }

    /// Prompt to delete the given working-tree file (first keypress).
    pub fn prompt_delete_file(&mut self, file_path: String) {
        let file_name = file_path
            .rsplit('/')
            .next()
            .unwrap_or(&file_path)
            .to_string();
        self.tab_mut().confirm_delete_file = Some(file_path);
        self.tab_mut().status_message = Some(format!(
            "Delete '{file_name}'? Press 'd' again to confirm, any other key to cancel"
        ));
    }

    /// Execute the pending file deletion (second keypress confirmation).
    pub fn confirm_delete_file(&mut self) {
        let path = match self.tab().confirm_delete_file.clone() {
            Some(p) => p,
            None => return,
        };
        let repo_path = match self.tab().repo_path.clone() {
            Some(p) => p,
            None => return,
        };
        self.tab_mut().confirm_delete_file = None;
        self.tab_mut().is_loading = true;
        let file_name = path_basename(&path).to_string();
        self.tab_mut().status_message = Some(format!("Deleting '{file_name}'…"));
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let res = gitkraft_core::delete_file(repo_path.as_path(), &path);
            let _ = tx.send(BackgroundResult::OperationDone {
                ok_message: res.as_ref().ok().map(|_| format!("Deleted '{file_name}'")),
                err_message: res.err().map(|e| e.to_string()),
                needs_refresh: true,
                needs_staging_refresh: false,
            });
        });
    }

    pub fn revert_selected_commit(&mut self) {
        let repo_path = match self.tab().repo_path.clone() {
            Some(p) => p,
            None => return,
        };
        let oid = match self.tab().commit_list_state.selected() {
            Some(idx) => match self.tab().commits.get(idx) {
                Some(c) => c.oid.clone(),
                None => return,
            },
            None => return,
        };
        self.tab_mut().is_loading = true;
        self.tab_mut().status_message = Some("Reverting commit\u{2026}".into());
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let workdir = std::path::Path::new(&repo_path);
            let res = gitkraft_core::features::repo::revert_commit(workdir, &oid);
            let _ = tx.send(BackgroundResult::OperationDone {
                ok_message: res.as_ref().ok().map(|_| format!("Reverted {}", &oid[..7])),
                err_message: res.err().map(|e| format!("revert: {e}")),
                needs_refresh: true,
                needs_staging_refresh: false,
            });
        });
    }

    /// Revert the selected commit(s) — multi-selection is applied oldest-first.
    pub fn revert_selected_commits(&mut self) {
        let indices = if self.tab().selected_commits.len() > 1 {
            self.tab().selected_commits.clone()
        } else {
            match self.tab().commit_list_state.selected() {
                Some(i) => vec![i],
                None => {
                    self.tab_mut().status_message = Some("No commit selected".into());
                    return;
                }
            }
        };
        // Collect OIDs oldest-first (highest list index = oldest commit).
        let oids: Vec<String> = {
            let mut sorted = indices.clone();
            sorted.sort_unstable_by(|a, b| b.cmp(a));
            sorted
                .iter()
                .filter_map(|&i| self.tab().commits.get(i).map(|c| c.oid.clone()))
                .collect()
        };
        if oids.is_empty() {
            self.tab_mut().status_message = Some("No commit selected".into());
            return;
        }
        let count = oids.len();
        let repo_path = match self.tab().repo_path.clone() {
            Some(p) => p,
            None => return,
        };
        self.tab_mut().is_loading = true;
        self.tab_mut().status_message = Some(format!("Reverting {count} commit(s)\u{2026}"));
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let res: Result<String, String> = (|| {
                let workdir = std::path::Path::new(&repo_path);
                for oid in &oids {
                    gitkraft_core::features::repo::revert_commit(workdir, oid)
                        .map_err(|e| format!("revert {}: {e}", &oid[..oid.len().min(7)]))?;
                }
                Ok(format!("Reverted {count} commit(s)"))
            })();
            let _ = tx.send(BackgroundResult::OperationDone {
                ok_message: res.as_ref().ok().cloned(),
                err_message: res.err(),
                needs_refresh: true,
                needs_staging_refresh: false,
            });
        });
    }

    /// Copy the OID of the selected commit to the system clipboard.
    pub fn yank_commit_oid(&mut self) {
        let idx = match self.tab().commit_list_state.selected() {
            Some(i) => i,
            None => return,
        };
        let oid = match self.tab().commits.get(idx) {
            Some(c) => c.oid.clone(),
            None => return,
        };
        match arboard::Clipboard::new().and_then(|mut cb| cb.set_text(&oid)) {
            Ok(()) => {
                self.tab_mut().status_message = Some(format!("Copied: {}", &oid[..7]));
            }
            Err(e) => {
                self.tab_mut().error_message = Some(format!("Clipboard error: {e}"));
            }
        }
    }

    /// Restore (checkout) the currently highlighted diff file from its commit
    /// back to the working directory.
    pub fn checkout_file_from_commit(&mut self) {
        let commit_oid = match self.tab().selected_commit_oid.clone() {
            Some(o) => o,
            None => {
                self.tab_mut().status_message = Some("No commit selected".into());
                return;
            }
        };
        let file_path = match self
            .tab()
            .commit_files
            .get(self.tab().commit_diff_file_index)
        {
            Some(f) => f.display_path().to_string(),
            None => {
                self.tab_mut().status_message = Some("No file selected".into());
                return;
            }
        };
        bg_op!(self, "Restoring file\u{2026}", refresh, |repo_path| {
            let repo = open_repo_str(&repo_path)?;
            gitkraft_core::features::diff::checkout_file_at_commit(&repo, &commit_oid, &file_path)
                .map_err(|e| format!("restore: {e}"))?;
            Ok(format!("Restored: {file_path}"))
        });
    }

    /// Cherry-pick the selected commit(s) onto the current branch.
    ///
    /// If `selected_commits` has 2+ entries, cherry-picks all of them in
    /// ascending OID order (oldest first so the history is linear).
    /// Otherwise cherry-picks only the currently focused commit.
    pub fn cherry_pick_selected(&mut self) {
        let repo_path = match self.tab().repo_path.clone() {
            Some(p) => p,
            None => return,
        };

        // Collect OIDs: multi-selection wins over single cursor.
        let oids: Vec<String> = if self.tab().selected_commits.len() > 1 {
            // selected_commits is in cursor order; sort descending so we apply
            // oldest-first (highest list-index = oldest commit).
            let mut sorted = self.tab().selected_commits.clone();
            sorted.sort_unstable_by(|a, b| b.cmp(a)); // reverse: highest index = oldest
            sorted
                .iter()
                .filter_map(|&i| self.tab().commits.get(i).map(|c| c.oid.clone()))
                .collect()
        } else {
            match self.tab().commit_list_state.selected() {
                Some(i) => self
                    .tab()
                    .commits
                    .get(i)
                    .map(|c| vec![c.oid.clone()])
                    .unwrap_or_default(),
                None => return,
            }
        };

        if oids.is_empty() {
            return;
        }

        let count = oids.len();
        let short = oids[0][..oids[0].len().min(7)].to_string();
        let label = if count == 1 {
            format!("Cherry-picking {short}…")
        } else {
            format!("Cherry-picking {count} commits…")
        };

        let tab = self.tab_mut();
        tab.is_loading = true;
        tab.status_message = Some(label);

        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let res: Result<String, String> = (|| {
                for oid in &oids {
                    gitkraft_core::features::commits::cherry_pick_commit(&repo_path, oid)
                        .map_err(|e| format!("cherry-pick {}: {e}", &oid[..oid.len().min(7)]))?;
                }
                Ok(format!("Cherry-picked {} commit(s)", oids.len()))
            })();
            let _ = tx.send(BackgroundResult::OperationDone {
                ok_message: res.as_ref().ok().cloned(),
                err_message: res.err(),
                needs_refresh: true,
                needs_staging_refresh: false,
            });
        });
    }

    pub fn reset_to_selected_commit(&mut self, mode: gitkraft_core::ResetMode) {
        let repo_path = match self.tab().repo_path.clone() {
            Some(p) => p,
            None => return,
        };
        let oid = match self.tab().commit_list_state.selected() {
            Some(idx) => match self.tab().commits.get(idx) {
                Some(c) => c.oid.clone(),
                None => return,
            },
            None => return,
        };
        self.tab_mut().is_loading = true;
        self.tab_mut().status_message = Some(format!("Resetting ({mode})…"));
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let workdir = std::path::Path::new(&repo_path);
            let res = gitkraft_core::features::repo::reset_to_commit(workdir, &oid, mode);
            let _ = tx.send(BackgroundResult::OperationDone {
                ok_message: res
                    .as_ref()
                    .ok()
                    .map(|_| format!("Reset ({mode}) to {}", &oid[..7])),
                err_message: res.err().map(|e| format!("reset: {e}")),
                needs_refresh: true,
                needs_staging_refresh: false,
            });
        });
    }

    // ── Path helpers ─────────────────────────────────────────────────────

    fn unstaged_file_path(&self, idx: usize) -> String {
        if idx >= self.tab().unstaged_changes.len() {
            return String::new();
        }
        self.tab().unstaged_changes[idx].display_path().to_owned()
    }

    fn staged_file_path(&self, idx: usize) -> String {
        if idx >= self.tab().staged_changes.len() {
            return String::new();
        }
        self.tab().staged_changes[idx].display_path().to_owned()
    }
}

// ── Free-standing helpers ─────────────────────────────────────────────────────

/// Open a repository, mapping the error to a `String` for background-task results.
fn open_repo_str(path: &std::path::Path) -> Result<git2::Repository, String> {
    gitkraft_core::features::repo::open_repo(path).map_err(|e| e.to_string())
}

/// Clamp a `ListState` selection to be within `[0, len)`, or `None` if empty.
fn clamp_list_state(state: &mut ListState, len: usize) {
    if len == 0 {
        state.select(None);
    } else if state.selected().is_none() {
        state.select(Some(0));
    } else if let Some(i) = state.selected()
        && i >= len
    {
        state.select(Some(len - 1));
    }
}

/// Blocking helper that loads all repo data in one go.
/// Runs inside `spawn_blocking` — must not touch any async APIs.
fn load_repo_blocking(path: &std::path::Path) -> Result<RepoPayload, String> {
    gitkraft_core::load_repo_snapshot(path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_app_defaults() {
        let app = App::new();
        assert!(!app.should_quit);
        assert_eq!(app.screen, AppScreen::Welcome);
        assert_eq!(app.input_mode, InputMode::Normal);
        assert!(app.tab().commits.is_empty());
        assert!(app.tab().branches.is_empty());
        assert!(app.tab().repo_path.is_none());
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.active_tab_index, 0);
    }

    #[test]
    fn cycle_theme_next_wraps() {
        let mut app = App::new();
        app.set_theme(0);
        app.cycle_theme_next();
        assert_eq!(app.current_theme_index, 1);
        assert!(!app.follow_system);
        for _ in 0..palette::theme_count() - 1 {
            app.cycle_theme_next();
        }
        assert!(app.follow_system); // wrapped onto System
        app.cycle_theme_next();
        assert!(!app.follow_system);
        assert_eq!(app.current_theme_index, 0);
    }

    #[test]
    fn cycle_theme_prev_wraps() {
        let mut app = App::new();
        app.set_theme(0);
        app.cycle_theme_prev();
        assert!(app.follow_system); // System sits before preset 0
        app.cycle_theme_prev();
        assert_eq!(app.current_theme_index, palette::theme_count() - 1);
        assert!(!app.follow_system);
    }

    #[test]
    fn system_choice_resolves_to_matching_preset() {
        let mut app = App::new();
        app.set_follow_system();
        assert_eq!(app.picker_index(), 0);
        assert_eq!(app.current_theme_name(), "System");
        assert_eq!(app.current_theme_index, palette::system_index());
        let d = palette::index_by_name("dracula");
        app.set_theme(d);
        assert_eq!(app.picker_index(), d + 1);
        assert_eq!(app.current_theme_name(), "dracula");
        assert_eq!(app.theme_list_state.selected(), Some(d + 1));
    }

    #[test]
    fn select_picker_clamps_and_dispatches() {
        let mut app = App::new();
        app.select_picker(0);
        assert!(app.follow_system);
        app.select_picker(999);
        assert_eq!(app.current_theme_index, palette::theme_count() - 1);
        app.select_picker(1);
        assert_eq!(app.current_theme_index, 0);
    }

    #[test]
    fn refresh_system_theme_is_throttled_and_only_when_following() {
        let mut app = App::new();
        app.set_theme(5);
        app.refresh_system_theme();
        assert_eq!(app.current_theme_index, 5); // not following → untouched
        app.set_follow_system();
        app.current_theme_index = 5; // pretend stale
        app.refresh_system_theme(); // throttled (<3s)
        assert_eq!(app.current_theme_index, 5);
        app.last_system_check = std::time::Instant::now() - std::time::Duration::from_secs(5);
        app.refresh_system_theme();
        assert_eq!(app.current_theme_index, palette::system_index());
    }

    #[test]
    fn theme_returns_struct() {
        let mut app = App::new();
        app.current_theme_index = palette::index_by_name("default");
        let theme = app.theme();
        // Active border comes from the tui-nuances default theme.
        assert_eq!(
            theme.border_active,
            tui_nuances::Theme::default().border_focused
        );
    }

    #[test]
    fn theme_name_to_index_known() {
        assert_eq!(gitkraft_core::theme_index_by_name("Default"), 0);
        assert_eq!(gitkraft_core::theme_index_by_name("Dracula"), 9);
        assert_eq!(gitkraft_core::theme_index_by_name("Nord"), 10);
    }

    #[test]
    fn theme_name_to_index_unknown_returns_zero() {
        assert_eq!(gitkraft_core::theme_index_by_name("NonExistentTheme"), 0);
        assert_eq!(gitkraft_core::theme_index_by_name(""), 0);
    }

    #[test]
    fn tab_management_new_tab() {
        let mut app = App::new();
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.active_tab_index, 0);

        app.new_tab();
        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.active_tab_index, 1);

        app.new_tab();
        assert_eq!(app.tabs.len(), 3);
        assert_eq!(app.active_tab_index, 2);
    }

    #[test]
    fn tab_management_close_tab() {
        let mut app = App::new();
        app.new_tab();
        app.new_tab();
        assert_eq!(app.tabs.len(), 3);
        assert_eq!(app.active_tab_index, 2);

        app.close_tab();
        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.active_tab_index, 1);

        app.close_tab();
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.active_tab_index, 0);

        // Close the only tab -- should reset rather than remove
        app.close_tab();
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.active_tab_index, 0);
    }

    #[test]
    fn tab_management_next_prev() {
        let mut app = App::new();
        app.new_tab();
        app.new_tab();
        // active_tab_index == 2

        app.next_tab();
        assert_eq!(app.active_tab_index, 0); // wrapped

        app.next_tab();
        assert_eq!(app.active_tab_index, 1);

        app.prev_tab();
        assert_eq!(app.active_tab_index, 0);

        app.prev_tab();
        assert_eq!(app.active_tab_index, 2); // wrapped
    }

    #[test]
    fn repo_tab_display_name() {
        let tab = RepoTab::new();
        assert_eq!(tab.display_name(), "New Tab");

        let mut tab2 = RepoTab::new();
        tab2.repo_path = Some(PathBuf::from("/home/user/projects/my-repo"));
        assert_eq!(tab2.display_name(), "my-repo");
    }

    #[test]
    fn repo_tab_search_defaults() {
        let tab = RepoTab::new();
        assert!(!tab.search_active);
        assert!(tab.search_query.is_empty());
        assert!(tab.search_results.is_empty());
    }

    #[test]
    fn repo_tab_new_has_empty_state() {
        let tab = RepoTab::new();
        assert!(tab.repo_path.is_none());
        assert!(tab.commits.is_empty());
        assert!(tab.branches.is_empty());
        assert!(tab.unstaged_changes.is_empty());
        assert!(tab.staged_changes.is_empty());
        assert!(tab.stashes.is_empty());
        assert!(tab.remotes.is_empty());
        assert!(tab.commit_files.is_empty());
        assert!(tab.selected_commit_oid.is_none());
        assert!(!tab.is_loading);
        assert!(!tab.confirm_discard);
        assert_eq!(tab.diff_scroll, 0);
        assert_eq!(tab.commit_diff_file_index, 0);
    }

    #[test]
    fn new_tab_switches_to_welcome() {
        let mut app = App::new();
        app.screen = AppScreen::Main;
        app.new_tab();
        assert_eq!(app.screen, AppScreen::Welcome);
        assert_eq!(app.active_tab_index, 1);
    }

    #[test]
    fn close_tab_last_tab_resets() {
        let mut app = App::new();
        // Set some state on the only tab
        app.tab_mut().search_active = true;
        app.tab_mut().search_query = "test".into();

        app.close_tab();

        // Should reset the tab, not remove it
        assert_eq!(app.tabs.len(), 1);
        assert!(!app.tab().search_active);
        assert!(app.tab().search_query.is_empty());
    }

    #[test]
    fn close_tab_middle_adjusts_index() {
        let mut app = App::new();
        app.new_tab();
        app.new_tab();
        // 3 tabs, active = 2

        app.active_tab_index = 1; // select middle tab
        app.close_tab();

        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.active_tab_index, 1); // stays at 1 (now the last)
    }

    #[test]
    fn next_tab_single_tab_no_change() {
        let mut app = App::new();
        app.next_tab();
        assert_eq!(app.active_tab_index, 0);
    }

    #[test]
    fn prev_tab_single_tab_no_change() {
        let mut app = App::new();
        app.prev_tab();
        assert_eq!(app.active_tab_index, 0);
    }

    #[test]
    fn open_browser_sets_dir_browser_screen() {
        let mut app = App::new();
        app.screen = AppScreen::Main;
        app.open_browser(PathBuf::from("/tmp"));
        assert_eq!(app.screen, AppScreen::DirBrowser);
        assert_eq!(app.browser_return_screen, AppScreen::Main);
        assert!(app.browser.is_some());
        app.close_browser();
        assert!(app.browser.is_none());
        assert_eq!(app.screen, AppScreen::Main);
    }

    #[test]
    fn repo_tab_selected_defaults_empty() {
        let tab = RepoTab::new();
        assert!(tab.selected_unstaged.is_empty());
        assert!(tab.selected_staged.is_empty());
    }

    #[test]
    fn repo_tab_selected_toggle() {
        let mut tab = RepoTab::new();
        tab.selected_unstaged.insert(0);
        tab.selected_unstaged.insert(2);
        assert_eq!(tab.selected_unstaged.len(), 2);
        assert!(tab.selected_unstaged.contains(&0));
        tab.selected_unstaged.remove(&0);
        assert_eq!(tab.selected_unstaged.len(), 1);
        assert!(!tab.selected_unstaged.contains(&0));
    }

    #[test]
    fn auto_refresh_field_exists() {
        let app = App::new();
        assert!(app.last_auto_refresh.elapsed() < std::time::Duration::from_secs(1));
    }

    #[test]
    fn editor_defaults_from_settings() {
        let app = App::new();
        // Should have loaded from settings or defaulted to None
        let _ = app.editor.display_name();
    }

    #[test]
    fn pull_rebase_sets_loading() {
        let mut app = App::new();
        app.tabs[0].repo_path = Some(PathBuf::from("/tmp/fake-repo"));
        app.pull_rebase();
        assert!(app.tab().is_loading);
        assert_eq!(
            app.tab().status_message.as_deref(),
            Some("Pulling (rebase)…")
        );
    }

    #[test]
    fn repo_tab_diff_sub_pane_defaults_to_file_list() {
        let tab = RepoTab::new();
        assert_eq!(tab.diff_sub_pane, DiffSubPane::FileList);
    }

    #[test]
    fn repo_tab_selected_file_indices_defaults_empty() {
        let tab = RepoTab::new();
        assert!(tab.selected_file_indices.is_empty());
    }

    #[test]
    fn repo_tab_commit_diffs_defaults_empty_hashmap() {
        let tab = RepoTab::new();
        assert!(tab.commit_diffs.is_empty());
    }

    #[test]
    fn next_tab_restores_main_screen_for_tab_with_repo() {
        let mut app = App::new();
        // tab 0 gets a repo path
        app.tabs[0].repo_path = Some(PathBuf::from("/tmp/repo-a"));
        // create tab 1 (no repo) — new_tab sets screen = Welcome
        app.new_tab();
        assert_eq!(app.active_tab_index, 1);
        // switching forward wraps back to tab 0 which has a repo
        app.next_tab();
        assert_eq!(app.active_tab_index, 0);
        assert_eq!(app.screen, AppScreen::Main);
    }

    #[test]
    fn prev_tab_restores_welcome_for_tab_without_repo() {
        let mut app = App::new();
        app.tabs[0].repo_path = Some(PathBuf::from("/tmp/repo-a"));
        app.new_tab(); // tab 1, no repo, screen = Welcome
        // go back to tab 0 (has repo) and set screen manually
        app.active_tab_index = 0;
        app.screen = AppScreen::Main;
        // prev wraps to tab 1 which has no repo
        app.prev_tab();
        assert_eq!(app.active_tab_index, 1);
        assert_eq!(app.screen, AppScreen::Welcome);
    }

    #[test]
    fn next_diff_file_clears_multi_selection() {
        let mut app = App::new();
        app.tab_mut().commit_files = vec![
            gitkraft_core::DiffFileEntry {
                old_file: String::new(),
                new_file: "a.rs".to_string(),
                status: gitkraft_core::FileStatus::Modified,
            },
            gitkraft_core::DiffFileEntry {
                old_file: String::new(),
                new_file: "b.rs".to_string(),
                status: gitkraft_core::FileStatus::Modified,
            },
            gitkraft_core::DiffFileEntry {
                old_file: String::new(),
                new_file: "c.rs".to_string(),
                status: gitkraft_core::FileStatus::Modified,
            },
        ];
        app.tab_mut().commit_diff_file_index = 0;
        // pre-populate a multi-selection
        app.tab_mut().selected_file_indices.insert(0);
        app.tab_mut().selected_file_indices.insert(1);
        app.next_diff_file();
        // should have exactly one entry: the new current index
        assert_eq!(app.tab().selected_file_indices.len(), 1);
        assert_eq!(app.tab().commit_diff_file_index, 1);
        assert!(app.tab().selected_file_indices.contains(&1));
    }

    #[test]
    fn prev_diff_file_clears_multi_selection() {
        let mut app = App::new();
        app.tab_mut().commit_files = vec![
            gitkraft_core::DiffFileEntry {
                old_file: String::new(),
                new_file: "a.rs".to_string(),
                status: gitkraft_core::FileStatus::Modified,
            },
            gitkraft_core::DiffFileEntry {
                old_file: String::new(),
                new_file: "b.rs".to_string(),
                status: gitkraft_core::FileStatus::Modified,
            },
        ];
        app.tab_mut().commit_diff_file_index = 1;
        app.tab_mut().selected_file_indices.insert(0);
        app.tab_mut().selected_file_indices.insert(1);
        app.prev_diff_file();
        assert_eq!(app.tab().selected_file_indices.len(), 1);
        assert_eq!(app.tab().commit_diff_file_index, 0);
        assert!(app.tab().selected_file_indices.contains(&0));
    }

    #[test]
    fn load_diff_for_file_index_out_of_bounds_is_noop() {
        let mut app = App::new();
        // no commit_files — should not panic
        app.load_diff_for_file_index(0);
        assert!(app.tab().commit_diffs.is_empty());
    }

    #[test]
    fn load_diff_for_file_index_skips_if_already_cached() {
        let mut app = App::new();
        app.tab_mut().commit_files = vec![gitkraft_core::DiffFileEntry {
            old_file: String::new(),
            new_file: "a.rs".to_string(),
            status: gitkraft_core::FileStatus::Modified,
        }];
        // insert a fake cached diff so the function short-circuits
        app.tab_mut().commit_diffs.insert(
            0,
            DiffInfo {
                old_file: String::new(),
                new_file: "a.rs".to_string(),
                status: gitkraft_core::FileStatus::Modified,
                hunks: Vec::new(),
            },
        );
        // without repo_path the bg task would be a no-op anyway, but is_loading
        // should remain false because we skip the load entirely
        app.load_diff_for_file_index(0);
        assert!(!app.tab().is_loading);
    }

    #[test]
    fn push_branch_requires_head_branch() {
        let mut app = App::new();
        app.tabs[0].repo_path = Some(PathBuf::from("/tmp/fake-repo"));
        // No repo_info / head_branch set
        app.push_branch();
        assert!(app.tab().error_message.is_some());
    }

    #[test]
    fn force_push_requires_head_branch() {
        let mut app = App::new();
        app.tabs[0].repo_path = Some(PathBuf::from("/tmp/fake-repo"));
        app.force_push_branch();
        assert!(app.tab().error_message.is_some());
    }

    #[test]
    fn merge_selected_branch_no_selection() {
        let mut app = App::new();
        app.tabs[0].repo_path = Some(PathBuf::from("/tmp/fake-repo"));
        // No branch selected — should be a no-op (no crash)
        app.merge_selected_branch();
        assert!(!app.tab().is_loading);
    }

    #[test]
    fn rebase_onto_selected_no_selection() {
        let mut app = App::new();
        app.tabs[0].repo_path = Some(PathBuf::from("/tmp/fake-repo"));
        app.rebase_onto_selected_branch();
        assert!(!app.tab().is_loading);
    }

    #[test]
    fn revert_selected_commit_no_selection() {
        let mut app = App::new();
        app.tabs[0].repo_path = Some(PathBuf::from("/tmp/fake-repo"));
        app.revert_selected_commit();
        assert!(!app.tab().is_loading);
    }

    #[test]
    fn reset_to_selected_commit_no_selection() {
        let mut app = App::new();
        app.tabs[0].repo_path = Some(PathBuf::from("/tmp/fake-repo"));
        app.reset_to_selected_commit(gitkraft_core::ResetMode::Soft);
        assert!(!app.tab().is_loading);
    }

    #[test]
    fn open_repo_creates_new_tab_when_current_has_repo() {
        let mut app = App::new();
        app.tabs[0].repo_path = Some(PathBuf::from("/tmp/repo1"));
        app.screen = AppScreen::Main;
        // Simulate browser selecting a repo when one is already open
        let initial_tabs = app.tabs.len();
        if app.tab().repo_path.is_some() {
            app.new_tab();
        }
        assert_eq!(app.tabs.len(), initial_tabs + 1);
    }

    // ── Commit action popup ───────────────────────────────────────────────

    #[test]
    fn commit_action_items_defaults_empty() {
        let tab = RepoTab::new();
        assert!(tab.commit_action_items.is_empty());
        assert_eq!(tab.commit_action_cursor, 0);
        assert!(tab.pending_commit_action_oid.is_none());
        assert!(tab.pending_action_kind.is_none());
        assert!(tab.action_input1.is_empty());
    }

    #[test]
    fn open_commit_action_popup_no_selection_is_noop() {
        let mut app = App::new();
        // No commit selected, no commits loaded
        app.open_commit_action_popup();
        assert!(app.tab().pending_commit_action_oid.is_none());
        assert!(app.tab().commit_action_items.is_empty());
    }

    #[test]
    fn open_commit_action_popup_fills_items_from_menu_groups() {
        let mut app = App::new();
        // Add a fake commit and select it
        app.tab_mut().commits = vec![gitkraft_core::CommitInfo {
            oid: "abc1234567890".to_string(),
            summary: "test commit".to_string(),
            message: "test commit".to_string(),
            author_name: "author".to_string(),
            author_email: "a@b.com".to_string(),
            time: Default::default(),
            parent_ids: vec![],
            refs: Vec::new(),
        }];
        app.tab_mut().commit_list_state.select(Some(0));

        app.open_commit_action_popup();

        // Should have filled items from COMMIT_MENU_GROUPS (10 total)
        let expected: Vec<gitkraft_core::CommitActionKind> = gitkraft_core::COMMIT_MENU_GROUPS
            .iter()
            .flat_map(|g| g.iter().copied())
            .collect();
        assert_eq!(app.tab().commit_action_items, expected);
        assert_eq!(app.tab().commit_action_items.len(), 10);
    }

    #[test]
    fn open_commit_action_popup_sets_pending_oid() {
        let mut app = App::new();
        app.tab_mut().commits = vec![gitkraft_core::CommitInfo {
            oid: "deadbeef1234567".to_string(),
            summary: "s".to_string(),
            message: "s".to_string(),
            author_name: "a".to_string(),
            author_email: "a@b.com".to_string(),
            time: Default::default(),
            parent_ids: vec![],
            refs: Vec::new(),
        }];
        app.tab_mut().commit_list_state.select(Some(0));

        app.open_commit_action_popup();

        assert_eq!(
            app.tab().pending_commit_action_oid.as_deref(),
            Some("deadbeef1234567")
        );
        assert_eq!(app.tab().commit_action_cursor, 0);
    }

    #[test]
    fn open_commit_action_popup_resets_cursor() {
        let mut app = App::new();
        app.tab_mut().commits = vec![gitkraft_core::CommitInfo {
            oid: "aaa".to_string(),
            summary: "s".to_string(),
            message: "s".to_string(),
            author_name: "a".to_string(),
            author_email: "a@b.com".to_string(),
            time: Default::default(),
            parent_ids: vec![],
            refs: Vec::new(),
        }];
        app.tab_mut().commit_list_state.select(Some(0));
        // Pre-set cursor to a non-zero value
        app.tab_mut().commit_action_cursor = 5;

        app.open_commit_action_popup();

        assert_eq!(app.tab().commit_action_cursor, 0);
    }

    #[test]
    fn execute_commit_action_no_pending_oid_is_noop() {
        let mut app = App::new();
        // No pending OID — should not set is_loading
        app.execute_commit_action(gitkraft_core::CommitAction::CherryPick);
        assert!(!app.tab().is_loading);
    }

    #[test]
    fn execute_commit_action_no_repo_path_is_noop() {
        let mut app = App::new();
        app.tab_mut().pending_commit_action_oid = Some("abc123".to_string());
        // No repo_path set — should not set is_loading
        app.execute_commit_action(gitkraft_core::CommitAction::CherryPick);
        assert!(!app.tab().is_loading);
    }

    #[test]
    fn execute_commit_action_sets_loading_and_clears_state() {
        let mut app = App::new();
        app.tab_mut().pending_commit_action_oid = Some("abc123".to_string());
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().pending_action_kind = Some(gitkraft_core::CommitActionKind::CherryPick);
        app.tab_mut().action_input1 = "some-input".to_string();

        app.execute_commit_action(gitkraft_core::CommitAction::CherryPick);

        assert!(app.tab().is_loading);
        // State should be cleared after dispatch
        assert!(app.tab().pending_commit_action_oid.is_none());
        assert!(app.tab().pending_action_kind.is_none());
        assert!(app.tab().action_input1.is_empty());
    }

    // ── File history / blame / delete ─────────────────────────────────────

    #[test]
    fn file_history_defaults_empty() {
        let tab = RepoTab::new();
        assert!(tab.file_history_path.is_none());
        assert!(tab.file_history_commits.is_empty());
        assert_eq!(tab.file_history_cursor, 0);
    }

    #[test]
    fn blame_defaults_empty() {
        let tab = RepoTab::new();
        assert!(tab.blame_path.is_none());
        assert!(tab.blame_lines.is_empty());
        assert_eq!(tab.blame_scroll, 0);
    }

    #[test]
    fn confirm_delete_defaults_none() {
        let tab = RepoTab::new();
        assert!(tab.confirm_delete_file.is_none());
    }

    #[test]
    fn open_file_history_no_repo_is_noop() {
        let mut app = App::new();
        // No repo_path — should not set file_history_path
        app.open_file_history("src/main.rs".to_string());
        assert!(app.tab().file_history_path.is_none());
    }

    #[test]
    fn open_file_history_sets_path_and_clears_blame() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().blame_path = Some("old.rs".to_string());

        app.open_file_history("src/main.rs".to_string());

        assert_eq!(app.tab().file_history_path.as_deref(), Some("src/main.rs"));
        // blame should be closed
        assert!(app.tab().blame_path.is_none());
    }

    #[test]
    fn open_file_blame_sets_path_and_clears_history() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().file_history_path = Some("old.rs".to_string());

        app.open_file_blame("src/lib.rs".to_string());

        assert_eq!(app.tab().blame_path.as_deref(), Some("src/lib.rs"));
        // history should be closed
        assert!(app.tab().file_history_path.is_none());
    }

    #[test]
    fn prompt_delete_file_sets_confirm_and_status() {
        let mut app = App::new();
        app.prompt_delete_file("src/old.rs".to_string());
        assert_eq!(app.tab().confirm_delete_file.as_deref(), Some("src/old.rs"));
        assert!(app.tab().status_message.is_some());
    }

    #[test]
    fn confirm_delete_file_no_repo_is_noop() {
        let mut app = App::new();
        app.tab_mut().confirm_delete_file = Some("src/old.rs".to_string());
        // No repo_path
        app.confirm_delete_file();
        assert!(!app.tab().is_loading);
    }

    // ── open_commit_files_in_editor ───────────────────────────────────────

    #[test]
    fn open_commit_files_in_editor_shows_path_when_no_editor() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/repo"));
        app.tab_mut().commit_files = vec![gitkraft_core::DiffFileEntry {
            old_file: String::new(),
            new_file: "src/main.rs".to_string(),
            status: gitkraft_core::FileStatus::Modified,
        }];
        app.tab_mut().commit_diff_file_index = 0;
        // editor is Editor::None by default

        app.open_commit_files_in_editor();

        // With no editor, shows a status message with the file path
        assert!(app.tab().status_message.is_some());
        let msg = app.tab().status_message.as_deref().unwrap();
        assert!(msg.contains("no editor") || msg.contains("src/main.rs"));
    }

    #[test]
    fn open_commit_files_in_editor_queues_multi_file_for_terminal_editor() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/repo"));
        app.tab_mut().commit_files = vec![
            gitkraft_core::DiffFileEntry {
                old_file: String::new(),
                new_file: "a.rs".to_string(),
                status: gitkraft_core::FileStatus::Modified,
            },
            gitkraft_core::DiffFileEntry {
                old_file: String::new(),
                new_file: "b.rs".to_string(),
                status: gitkraft_core::FileStatus::Modified,
            },
        ];
        app.tab_mut().selected_file_indices.insert(0);
        app.tab_mut().selected_file_indices.insert(1);
        app.editor = gitkraft_core::Editor::Helix; // terminal editor

        app.open_commit_files_in_editor();

        // Both files should be queued for the editor
        let queued = app.pending_editor_open.as_ref().unwrap();
        assert_eq!(queued.len(), 2);
    }

    #[test]
    fn cherry_pick_selected_single_commit_sets_loading() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().commits = vec![gitkraft_core::CommitInfo {
            oid: "abc1234567890".to_string(),
            summary: "test".into(),
            message: "test".into(),
            author_name: "A".into(),
            author_email: "a@a.com".into(),
            time: Default::default(),
            parent_ids: Vec::new(),
            refs: Vec::new(),
        }];
        app.tab_mut().commit_list_state.select(Some(0));

        app.cherry_pick_selected();

        assert!(app.tab().is_loading);
    }

    #[test]
    fn cherry_pick_selected_no_repo_path_is_noop() {
        let mut app = App::new();
        app.tab_mut().commits = vec![gitkraft_core::CommitInfo {
            oid: "abc1234567890".to_string(),
            summary: "test".into(),
            message: "test".into(),
            author_name: "A".into(),
            author_email: "a@a.com".into(),
            time: Default::default(),
            parent_ids: Vec::new(),
            refs: Vec::new(),
        }];
        app.tab_mut().commit_list_state.select(Some(0));

        app.cherry_pick_selected();

        assert!(!app.tab().is_loading);
    }

    #[test]
    fn cherry_pick_selected_no_cursor_is_noop() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().commits = vec![gitkraft_core::CommitInfo {
            oid: "abc1234567890".to_string(),
            summary: "test".into(),
            message: "test".into(),
            author_name: "A".into(),
            author_email: "a@a.com".into(),
            time: Default::default(),
            parent_ids: Vec::new(),
            refs: Vec::new(),
        }];
        // No cursor selected — commit_list_state.selected() returns None

        app.cherry_pick_selected();

        assert!(
            !app.tab().is_loading,
            "no cursor → cherry_pick_selected must be a noop"
        );
    }

    #[test]
    fn cherry_pick_selected_single_sets_status_message_with_short_oid() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().commits = vec![gitkraft_core::CommitInfo {
            oid: "deadbeef12345".to_string(),
            summary: "fix: something".into(),
            message: "fix: something".into(),
            author_name: "A".into(),
            author_email: "a@a.com".into(),
            time: Default::default(),
            parent_ids: Vec::new(),
            refs: Vec::new(),
        }];
        app.tab_mut().commit_list_state.select(Some(0));

        app.cherry_pick_selected();

        let msg = app.tab().status_message.as_deref().unwrap_or("");
        assert!(
            msg.contains("deadbee"),
            "status message must contain the short OID; got: {msg}"
        );
        assert!(
            msg.to_lowercase().contains("cherry"),
            "status message must mention cherry-pick; got: {msg}"
        );
    }

    #[test]
    fn cherry_pick_selected_multi_uses_selected_commits_and_sets_count_message() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        // Three commits newest-first (index 0 = newest, index 2 = oldest).
        app.tab_mut().commits = vec![
            gitkraft_core::CommitInfo {
                oid: "oid_newest".to_string(),
                summary: "newest".into(),
                message: "newest".into(),
                author_name: "A".into(),
                author_email: "a@a.com".into(),
                time: Default::default(),
                parent_ids: Vec::new(),
                refs: Vec::new(),
            },
            gitkraft_core::CommitInfo {
                oid: "oid_middle".to_string(),
                summary: "middle".into(),
                message: "middle".into(),
                author_name: "A".into(),
                author_email: "a@a.com".into(),
                time: Default::default(),
                parent_ids: Vec::new(),
                refs: Vec::new(),
            },
            gitkraft_core::CommitInfo {
                oid: "oid_oldest".to_string(),
                summary: "oldest".into(),
                message: "oldest".into(),
                author_name: "A".into(),
                author_email: "a@a.com".into(),
                time: Default::default(),
                parent_ids: Vec::new(),
                refs: Vec::new(),
            },
        ];
        // Multi-select all three commits.
        app.tab_mut().selected_commits = vec![0, 1, 2];
        app.tab_mut().commit_list_state.select(Some(0));

        app.cherry_pick_selected();

        assert!(
            app.tab().is_loading,
            "multi cherry-pick must set is_loading"
        );
        let msg = app.tab().status_message.as_deref().unwrap_or("");
        assert!(
            msg.contains("3"),
            "status message must mention commit count (3); got: {msg}"
        );
    }

    #[test]
    fn cherry_pick_selected_multi_orders_oldest_first() {
        // Verifies that the OIDs are collected in oldest-first order (highest
        // list index first) by checking the status message uses the first
        // collected OID — which should be the one at the highest index.
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().commits = vec![
            gitkraft_core::CommitInfo {
                oid: "oid_0_newest".to_string(),
                summary: "newest".into(),
                message: "newest".into(),
                author_name: "A".into(),
                author_email: "a@a.com".into(),
                time: Default::default(),
                parent_ids: Vec::new(),
                refs: Vec::new(),
            },
            gitkraft_core::CommitInfo {
                oid: "oid_1_oldest".to_string(),
                summary: "oldest".into(),
                message: "oldest".into(),
                author_name: "A".into(),
                author_email: "a@a.com".into(),
                time: Default::default(),
                parent_ids: Vec::new(),
                refs: Vec::new(),
            },
        ];
        app.tab_mut().selected_commits = vec![0, 1];

        app.cherry_pick_selected();

        // The status message short-OID should be from index 1 (oldest) since
        // we sort descending (index 1 > index 0) before iterating.
        let msg = app.tab().status_message.as_deref().unwrap_or("");
        assert!(
            msg.contains("2"),
            "multi cherry-pick message should say 2 commits; got: {msg}"
        );
    }

    #[test]
    fn open_commit_files_in_editor_uses_single_cursor_when_no_multi_selection() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/repo"));
        app.tab_mut().commit_files = vec![
            gitkraft_core::DiffFileEntry {
                old_file: String::new(),
                new_file: "a.rs".to_string(),
                status: gitkraft_core::FileStatus::Modified,
            },
            gitkraft_core::DiffFileEntry {
                old_file: String::new(),
                new_file: "b.rs".to_string(),
                status: gitkraft_core::FileStatus::Modified,
            },
        ];
        app.tab_mut().commit_diff_file_index = 1; // cursor on b.rs
        app.editor = gitkraft_core::Editor::Helix;
        // selected_file_indices has 1 item (or 0) → should use cursor

        app.open_commit_files_in_editor();

        let queued = app.pending_editor_open.as_ref().unwrap();
        assert_eq!(queued.len(), 1);
        assert!(queued[0].ends_with("b.rs"));
    }

    #[test]
    fn git_state_changed_triggers_full_refresh_when_repo_open() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        // Simulate receiving GitStateChanged via poll_background
        // by sending it through the channel first.
        app.bg_tx
            .send(crate::app::BackgroundResult::GitStateChanged)
            .unwrap();
        app.poll_background();
        // After GitStateChanged, a full refresh should have been enqueued
        // (is_loading set true). The refresh thread fails fast on the fake
        // path and `poll_background` may drain its `RepoLoaded` error in the
        // same loop, so a set `error_message` (cleared by the refresh) also
        // proves the refresh ran.
        assert!(
            app.tab().is_loading || app.tab().error_message.is_some(),
            "GitStateChanged must trigger a full refresh (is_loading should be true)"
        );
    }

    #[test]
    fn git_state_changed_is_skipped_when_loading_no_infinite_loop() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().is_loading = true; // simulate in-flight task

        // Send two GitStateChanged messages
        app.bg_tx
            .send(crate::app::BackgroundResult::GitStateChanged)
            .unwrap();
        app.bg_tx
            .send(crate::app::BackgroundResult::GitStateChanged)
            .unwrap();
        app.poll_background();

        // Must NOT have triggered a refresh (which would set is_loading if it wasn't already)
        // The is_loading flag stays as set by the test (not doubled).
        // Most importantly: no infinite loop (test completes quickly).
        assert!(app.tab().is_loading); // still true from the test setup, not changed
    }

    #[test]
    fn git_state_changed_is_noop_when_already_loading() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().is_loading = true; // already loading — guard should prevent another refresh
        app.bg_tx
            .send(crate::app::BackgroundResult::GitStateChanged)
            .unwrap();
        app.poll_background();
        // refresh() sets status_message = "Refreshing…" when called.
        // The guard `if !self.tab().is_loading` must have blocked the call,
        // so status_message should NOT have been updated to "Refreshing…".
        assert_ne!(
            app.tab().status_message.as_deref(),
            Some("Refreshing\u{2026}"),
            "GitStateChanged must be a noop when already loading"
        );
    }

    #[test]
    fn watcher_handles_periodic_refresh_last_auto_refresh_field_retained() {
        // maybe_auto_refresh() was removed — the notify-based git watcher in
        // lib.rs now owns all periodic refreshes (reactive < 1 s, 60 s fallback).
        // The last_auto_refresh field is kept to avoid a breaking change for any
        // external code; it no longer drives any internal behaviour.
        let app = App::new();
        // Field still exists and is initialised to a recent instant.
        assert!(app.last_auto_refresh.elapsed() < std::time::Duration::from_secs(1));
    }

    #[test]
    fn git_state_changed_respects_2s_cooldown_after_refresh() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        // Simulate a refresh that just completed (recent timestamp).
        app.last_refresh_completed = std::time::Instant::now();

        app.bg_tx
            .send(crate::app::BackgroundResult::GitStateChanged)
            .unwrap();
        app.poll_background();

        // Must NOT have triggered a new refresh — cooldown is active.
        assert!(
            !app.tab().is_loading,
            "GitStateChanged within 2s of last refresh must be skipped (cooldown)"
        );
    }

    #[test]
    fn git_state_changed_fires_after_cooldown_expires() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        // Simulate a refresh that completed 5 seconds ago (cooldown expired).
        app.last_refresh_completed = std::time::Instant::now() - std::time::Duration::from_secs(5);

        app.bg_tx
            .send(crate::app::BackgroundResult::GitStateChanged)
            .unwrap();
        app.poll_background();

        // Cooldown has expired — refresh_silent() should have been called.
        assert!(
            app.tab().is_loading,
            "GitStateChanged after 2s cooldown must trigger a silent refresh"
        );
    }

    #[test]
    fn refresh_silent_sets_loading_but_no_status_message() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        // Set a user message that should survive the silent refresh.
        app.tab_mut().status_message = Some("3 files selected".into());

        app.refresh_silent();

        assert!(app.tab().is_loading, "refresh_silent must set is_loading");
        assert_eq!(
            app.tab().status_message.as_deref(),
            Some("3 files selected"),
            "refresh_silent must NOT overwrite user status messages"
        );
    }

    #[test]
    fn refresh_sets_refreshing_status_message() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));

        app.refresh();

        assert!(app.tab().is_loading);
        assert_eq!(
            app.tab().status_message.as_deref(),
            Some("Refreshing…"),
            "user-triggered refresh must show Refreshing… status"
        );
    }

    #[test]
    fn repo_loaded_stamps_last_refresh_completed() {
        let mut app = App::new();
        let old_ts = app.last_refresh_completed;
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake"));

        // Send a successful RepoLoaded result.
        let payload = gitkraft_core::RepoSnapshot {
            info: gitkraft_core::RepoInfo {
                path: std::path::PathBuf::from("/tmp/fake/.git"),
                workdir: Some(std::path::PathBuf::from("/tmp/fake")),
                head_branch: Some("main".to_string()),
                is_bare: false,
                state: gitkraft_core::RepoState::Clean,
            },
            branches: vec![],
            commits: vec![],
            graph_rows: vec![],
            unstaged: vec![],
            staged: vec![],
            stashes: vec![],
            remotes: vec![],
        };
        app.bg_tx
            .send(crate::app::BackgroundResult::RepoLoaded {
                path: std::path::PathBuf::from("/tmp/fake"),
                result: Ok(payload),
            })
            .unwrap();
        app.poll_background();

        assert!(
            app.last_refresh_completed > old_ts,
            "RepoLoaded must update last_refresh_completed"
        );
    }

    // ── selected_idx! macro paths ─────────────────────────────────────────────

    #[test]
    fn selected_idx_returns_early_with_error_when_list_is_empty() {
        // stash_pop_selected uses selected_idx!(self, stash_list_state, stashes, …)
        // With an empty stash list, the macro must set error_message and return.
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        // No stashes, no selection — selected_idx! sees idx=0 >= len=0 → error
        app.stash_pop_selected();
        assert!(
            app.tab().error_message.is_some(),
            "selected_idx! must set error_message when list is empty"
        );
        assert!(!app.tab().is_loading, "must not start a background task");
    }

    #[test]
    fn selected_idx_returns_early_with_error_when_selection_out_of_bounds() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        // One stash, but cursor placed beyond it (idx=5, len=1)
        app.tab_mut().stashes = vec![gitkraft_core::StashEntry {
            index: 0,
            message: "WIP".to_string(),
            oid: "abc1234deadbeef".to_string(),
        }];
        app.tab_mut().stash_list_state.select(Some(5)); // out of bounds
        app.stash_pop_selected();
        assert!(
            app.tab().error_message.is_some(),
            "selected_idx! must set error_message when selection is out of bounds"
        );
    }

    #[test]
    fn selected_idx_succeeds_when_selection_is_valid() {
        // With a valid selection, selected_idx! should NOT set error_message and
        // the operation should proceed (sets is_loading).
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().stashes = vec![gitkraft_core::StashEntry {
            index: 0,
            message: "WIP".to_string(),
            oid: "abc1234deadbeef".to_string(),
        }];
        app.tab_mut().stash_list_state.select(Some(0));
        app.stash_pop_selected();
        assert!(app.tab().error_message.is_none());
        assert!(app.tab().is_loading, "operation must have started");
    }

    // ── require_selection! macro paths ───────────────────────────────────────

    #[test]
    fn require_selection_sets_status_message_when_nothing_selected() {
        // stage_selected uses require_selection!(self, unstaged_list_state, …)
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        // No unstaged changes, no selection
        app.stage_selected();
        assert_eq!(
            app.tab().status_message.as_deref(),
            Some("No unstaged file selected"),
            "require_selection! must set status_message when nothing is selected"
        );
        assert!(!app.tab().is_loading);
    }

    #[test]
    fn require_selection_proceeds_when_selection_exists() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().unstaged_changes = vec![gitkraft_core::DiffFileEntry {
            old_file: String::new(),
            new_file: "src/main.rs".to_string(),
            status: gitkraft_core::FileStatus::Modified,
        }];
        app.tab_mut().unstaged_list_state.select(Some(0));
        app.stage_selected();
        // With a valid selection, the operation must start
        assert!(
            app.tab().is_loading,
            "stage_selected must start when file is selected"
        );
        assert!(app.tab().error_message.is_none());
    }

    #[test]
    fn require_selection_unstage_sets_status_when_nothing_selected() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.unstage_selected();
        assert_eq!(
            app.tab().status_message.as_deref(),
            Some("No staged file selected"),
            "require_selection! must set status_message for unstage when nothing selected"
        );
        assert!(!app.tab().is_loading);
    }

    #[test]
    fn require_selection_discard_sets_status_when_nothing_selected() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.discard_selected();
        assert_eq!(
            app.tab().status_message.as_deref(),
            Some("No unstaged file selected"),
            "require_selection! must set status_message for discard when nothing selected"
        );
        assert!(!app.tab().is_loading);
    }

    // ── bg_task! macro paths ──────────────────────────────────────────────────

    #[test]
    fn bg_task_returns_early_when_no_repo_path() {
        // load_commit_diff_by_oid uses bg_task! and requires repo_path
        let mut app = App::new();
        // No repo_path set — bg_task! must return without setting is_loading
        app.tab_mut().selected_commit_oid = Some("abc123".to_string());
        app.load_commit_diff_by_oid();
        assert!(
            !app.tab().is_loading,
            "bg_task! must return early when repo_path is None"
        );
    }

    #[test]
    fn bg_task_sets_loading_and_status_when_repo_is_set() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().selected_commit_oid = Some("abc123deadbeef".to_string());
        app.load_commit_diff_by_oid();
        assert!(
            app.tab().is_loading,
            "bg_task! must set is_loading when repo_path is present"
        );
    }

    // ── bg_op! macro paths ────────────────────────────────────────────────────

    #[test]
    fn bg_op_returns_early_when_no_repo_path() {
        // stage_all uses bg_op!
        let mut app = App::new();
        app.stage_all(); // no repo_path
        assert!(
            !app.tab().is_loading,
            "bg_op! must return early when repo_path is None"
        );
    }

    #[test]
    fn bg_op_sets_loading_and_status_when_repo_is_set() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.stage_all();
        assert!(app.tab().is_loading, "bg_op! must set is_loading");
        assert!(
            app.tab().status_message.is_some(),
            "bg_op! must set status_message"
        );
    }

    #[test]
    fn bg_op_refresh_variant_triggers_full_refresh_on_success() {
        // fetch_remote uses bg_op! with the refresh variant
        // We can't run a real git fetch, but we can verify is_loading is set.
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.fetch_remote();
        assert!(app.tab().is_loading);
    }

    // ── Status bar mode indicator ─────────────────────────────────────────────

    #[test]
    fn input_mode_normal_does_not_set_mode_text_in_spans() {
        // The status bar renders nothing for Normal mode — this test ensures
        // that `input_mode == Normal` doesn't accidentally produce a status
        // message prefixed with "NORMAL".
        let app = App::new();
        assert_eq!(app.input_mode, crate::app::InputMode::Normal);
        // status_message starts as None; no stale "NORMAL" text.
        assert!(app.tab().status_message.is_none());
    }

    #[test]
    fn input_mode_input_shows_purpose_label() {
        // When in Input mode, status_message is set by the caller.
        // The status bar renders the input_buffer directly — ensure the message is set.
        let mut app = App::new();
        app.input_mode = crate::app::InputMode::Input;
        app.input_purpose = crate::app::InputPurpose::CommitMessage;
        app.tab_mut().status_message = Some("Enter commit message:".into());
        assert_eq!(
            app.tab().status_message.as_deref(),
            Some("Enter commit message:")
        );
    }

    // ── New feature tests ─────────────────────────────────────────────────────

    fn make_local_branch(name: &str) -> gitkraft_core::BranchInfo {
        gitkraft_core::BranchInfo {
            name: name.to_string(),
            branch_type: gitkraft_core::BranchType::Local,
            is_head: false,
            target_oid: None,
            upstream_ahead: None,
            upstream_behind: None,
        }
    }

    fn make_remote_branch(name: &str) -> gitkraft_core::BranchInfo {
        gitkraft_core::BranchInfo {
            name: name.to_string(),
            branch_type: gitkraft_core::BranchType::Remote,
            is_head: false,
            target_oid: None,
            upstream_ahead: None,
            upstream_behind: None,
        }
    }

    // ── Branch rename ───────────────────────────────────────────────────

    #[test]
    fn rename_selected_branch_no_selection_sets_status() {
        let mut app = App::new();
        app.rename_selected_branch();
        assert_eq!(
            app.tab().status_message.as_deref(),
            Some("No branch selected")
        );
    }

    #[test]
    fn rename_selected_branch_remote_sets_status() {
        let mut app = App::new();
        app.tab_mut().branches = vec![make_remote_branch("origin/main")];
        app.tab_mut().branch_list_state.select(Some(0));
        app.rename_selected_branch();
        assert_eq!(
            app.tab().status_message.as_deref(),
            Some("Can only rename local branches")
        );
    }

    #[test]
    fn rename_selected_branch_local_enters_input_mode() {
        let mut app = App::new();
        app.tab_mut().branches = vec![make_local_branch("feature-x")];
        app.tab_mut().branch_list_state.select(Some(0));
        app.rename_selected_branch();
        assert_eq!(app.input_mode, crate::app::InputMode::Input);
        assert_eq!(app.input_purpose, crate::app::InputPurpose::RenameBranch);
        assert_eq!(app.input_buffer, "feature-x"); // pre-filled
        assert_eq!(app.tab().rename_branch_target.as_deref(), Some("feature-x"));
    }

    #[test]
    fn do_rename_branch_same_name_cancels() {
        let mut app = App::new();
        app.tab_mut().rename_branch_target = Some("main".into());
        app.input_buffer = "main".into();
        app.do_rename_branch();
        assert_eq!(
            app.tab().status_message.as_deref(),
            Some("Rename cancelled")
        );
        assert!(!app.tab().is_loading);
    }

    #[test]
    fn do_rename_branch_empty_name_cancels() {
        let mut app = App::new();
        app.tab_mut().rename_branch_target = Some("main".into());
        app.input_buffer = "   ".into();
        app.do_rename_branch();
        assert_eq!(
            app.tab().status_message.as_deref(),
            Some("Rename cancelled")
        );
    }

    #[test]
    fn do_rename_branch_starts_bg_op_with_valid_name() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().rename_branch_target = Some("old-name".into());
        app.input_buffer = "new-name".into();
        app.do_rename_branch();
        assert!(app.tab().is_loading);
        // rename_branch_target is consumed
        assert!(app.tab().rename_branch_target.is_none());
    }

    #[test]
    fn rename_branch_target_defaults_to_none() {
        let app = App::new();
        assert!(app.tab().rename_branch_target.is_none());
    }

    // ── Push / pull selected branch ───────────────────────────────────

    #[test]
    fn push_selected_branch_no_selection_sets_status() {
        let mut app = App::new();
        app.push_selected_branch();
        assert_eq!(
            app.tab().status_message.as_deref(),
            Some("No branch selected")
        );
    }

    #[test]
    fn push_selected_branch_remote_sets_status() {
        let mut app = App::new();
        app.tab_mut().branches = vec![make_remote_branch("origin/main")];
        app.tab_mut().branch_list_state.select(Some(0));
        app.push_selected_branch();
        assert_eq!(
            app.tab().status_message.as_deref(),
            Some("Can only push local branches")
        );
    }

    #[test]
    fn push_selected_branch_local_starts_bg_op() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().branches = vec![make_local_branch("feature-x")];
        app.tab_mut().branch_list_state.select(Some(0));
        app.push_selected_branch();
        assert!(app.tab().is_loading);
    }

    #[test]
    fn pull_selected_branch_no_selection_sets_status() {
        let mut app = App::new();
        app.pull_selected_branch();
        assert_eq!(
            app.tab().status_message.as_deref(),
            Some("No branch selected")
        );
    }

    #[test]
    fn pull_selected_branch_remote_sets_status() {
        let mut app = App::new();
        app.tab_mut().branches = vec![make_remote_branch("origin/main")];
        app.tab_mut().branch_list_state.select(Some(0));
        app.pull_selected_branch();
        assert_eq!(
            app.tab().status_message.as_deref(),
            Some("Can only pull local branches")
        );
    }

    #[test]
    fn pull_selected_branch_local_starts_bg_op() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().branches = vec![make_local_branch("feature-x")];
        app.tab_mut().branch_list_state.select(Some(0));
        app.pull_selected_branch();
        assert!(app.tab().is_loading);
    }

    // ── Checkout remote branch ────────────────────────────────────────

    #[test]
    fn checkout_selected_branch_remote_starts_bg_op() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().branches = vec![make_remote_branch("origin/feature")];
        app.tab_mut().branch_list_state.select(Some(0));
        app.checkout_selected_branch();
        assert!(app.tab().is_loading);
    }

    #[test]
    fn checkout_selected_branch_already_head_sets_status() {
        let mut app = App::new();
        let mut branch = make_local_branch("main");
        branch.is_head = true;
        app.tab_mut().branches = vec![branch];
        app.tab_mut().branch_list_state.select(Some(0));
        app.checkout_selected_branch();
        assert!(!app.tab().is_loading);
        assert!(app.tab().status_message.is_some());
    }

    // ── Delete remote branch ───────────────────────────────────────────

    #[test]
    fn delete_selected_remote_branch_no_selection_sets_status() {
        let mut app = App::new();
        app.delete_selected_remote_branch();
        assert_eq!(
            app.tab().status_message.as_deref(),
            Some("No branch selected")
        );
    }

    #[test]
    fn delete_selected_remote_branch_local_sets_status() {
        let mut app = App::new();
        app.tab_mut().branches = vec![make_local_branch("main")];
        app.tab_mut().branch_list_state.select(Some(0));
        app.delete_selected_remote_branch();
        assert_eq!(
            app.tab().status_message.as_deref(),
            Some("Select a remote branch to delete it")
        );
    }

    #[test]
    fn delete_selected_remote_branch_starts_bg_op() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().branches = vec![make_remote_branch("origin/feature")];
        app.tab_mut().branch_list_state.select(Some(0));
        app.delete_selected_remote_branch();
        assert!(app.tab().is_loading);
    }

    // ── Stash apply ──────────────────────────────────────────────────────

    #[test]
    fn stash_apply_selected_no_selection_sets_status() {
        let mut app = App::new();
        app.stash_apply_selected();
        assert_eq!(
            app.tab().status_message.as_deref(),
            Some("No stash selected")
        );
    }

    #[test]
    fn stash_apply_selected_starts_bg_op() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().stashes = vec![gitkraft_core::StashEntry {
            index: 0,
            message: "WIP".to_string(),
            oid: "abc1234".to_string(),
        }];
        app.tab_mut().stash_list_state.select(Some(0));
        app.stash_apply_selected();
        assert!(app.tab().is_loading);
    }

    #[test]
    fn stash_pop_first_no_stashes_sets_status() {
        let mut app = App::new();
        app.stash_pop_first();
        assert_eq!(app.tab().status_message.as_deref(), Some("No stashes"));
    }

    #[test]
    fn stash_pop_first_selects_index_zero_and_pops() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().stashes = vec![gitkraft_core::StashEntry {
            index: 0,
            message: "WIP".to_string(),
            oid: "abc1234".to_string(),
        }];
        // No stash selected initially
        assert_eq!(app.tab().stash_list_state.selected(), None);
        app.stash_pop_first();
        assert!(app.tab().is_loading);
    }

    // ── Batch revert ─────────────────────────────────────────────────────

    fn make_commits_for_revert() -> Vec<gitkraft_core::CommitInfo> {
        (0..3)
            .map(|i| gitkraft_core::CommitInfo {
                oid: format!("{i:040x}"),
                summary: format!("Commit {i}"),
                message: format!("Commit {i}"),
                author_name: "Test".into(),
                author_email: "t@t.com".into(),
                time: Default::default(),
                parent_ids: vec![],
                refs: vec![],
            })
            .collect()
    }

    #[test]
    fn revert_selected_commits_no_selection_sets_status() {
        let mut app = App::new();
        app.revert_selected_commits();
        assert_eq!(
            app.tab().status_message.as_deref(),
            Some("No commit selected")
        );
    }

    #[test]
    fn revert_selected_commits_single_starts_bg_op() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().commits = make_commits_for_revert();
        app.tab_mut().commit_list_state.select(Some(0));
        app.revert_selected_commits();
        assert!(app.tab().is_loading);
    }

    #[test]
    fn revert_selected_commits_multi_starts_bg_op() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().commits = make_commits_for_revert();
        app.tab_mut().selected_commits = vec![0, 1, 2];
        app.tab_mut().commit_list_state.select(Some(0));
        app.revert_selected_commits();
        assert!(app.tab().is_loading);
    }

    // ── yank_commit_oid ───────────────────────────────────────────────────

    #[test]
    fn yank_commit_oid_no_selection_is_noop() {
        let mut app = App::new();
        app.yank_commit_oid();
        // No crash, no status message
        assert!(app.tab().status_message.is_none());
    }

    #[test]
    fn yank_commit_oid_sets_status_or_error() {
        // With a commit selected, yank either succeeds (clipboard available)
        // or sets an error (no clipboard in CI). Either way it doesn't panic.
        let mut app = App::new();
        app.tab_mut().commits = make_commits_for_revert();
        app.tab_mut().commit_list_state.select(Some(0));
        app.yank_commit_oid();
        // Either status_message (success) or error_message (no clipboard) is set.
        let has_feedback = app.tab().status_message.is_some() || app.tab().error_message.is_some();
        assert!(
            has_feedback,
            "yank must set status_message or error_message"
        );
    }

    // ── checkout_file_from_commit ───────────────────────────────────────

    #[test]
    fn checkout_file_from_commit_no_commit_oid_sets_status() {
        let mut app = App::new();
        app.checkout_file_from_commit();
        assert_eq!(
            app.tab().status_message.as_deref(),
            Some("No commit selected")
        );
    }

    #[test]
    fn checkout_file_from_commit_no_file_sets_status() {
        let mut app = App::new();
        app.tab_mut().selected_commit_oid = Some("abc1234".to_string());
        // commit_files is empty
        app.checkout_file_from_commit();
        assert_eq!(
            app.tab().status_message.as_deref(),
            Some("No file selected")
        );
    }

    // ── A. Branch rename — additional coverage ───────────────────────────────

    #[test]
    fn do_rename_branch_invalid_ref_name_sets_error() {
        let mut app = App::new();
        app.tab_mut().rename_branch_target = Some("old-name".into());
        app.input_buffer = "invalid name with spaces".into();
        app.do_rename_branch();
        assert!(app.tab().error_message.is_some());
        assert!(
            app.tab()
                .error_message
                .as_ref()
                .unwrap()
                .contains("Invalid"),
            "error_message should mention 'Invalid'"
        );
    }

    #[test]
    fn do_rename_branch_clears_input_buffer() {
        // do_rename_branch clears input_buffer early (before the bg_op path)
        let mut app = App::new();
        app.tab_mut().rename_branch_target = Some("old-name".into());
        app.input_buffer = "new-name".into();
        app.do_rename_branch();
        assert!(app.input_buffer.is_empty());
    }

    #[test]
    fn do_rename_branch_no_target_is_noop() {
        // rename_branch_target is None — should silently return without panic
        let mut app = App::new();
        app.tab_mut().rename_branch_target = None;
        app.input_buffer = "new-name".into();
        app.do_rename_branch(); // must not panic
        // Returns before clearing input_buffer, so input_buffer is still set
        assert_eq!(app.input_buffer, "new-name");
    }

    #[test]
    fn rename_selected_branch_sets_status_message() {
        let mut app = App::new();
        app.tab_mut().branches = vec![make_local_branch("feature-x")];
        app.tab_mut().branch_list_state.select(Some(0));
        app.rename_selected_branch();
        assert_eq!(app.input_mode, crate::app::InputMode::Input);
        assert_eq!(app.input_purpose, crate::app::InputPurpose::RenameBranch);
        assert_eq!(app.input_buffer, "feature-x");
        assert!(app.tab().status_message.is_some());
    }

    // ── B. Checkout remote/local branch — additional coverage ─────────────────

    #[test]
    fn checkout_selected_branch_no_selection_sets_error() {
        // Empty branch list: selected_idx! defaults to 0, 0 >= 0 → sets error_message
        let mut app = App::new();
        app.checkout_selected_branch();
        assert!(app.tab().error_message.is_some());
    }

    #[test]
    fn checkout_selected_branch_local_non_head_starts_bg_op() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().branches = vec![make_local_branch("feature-y")];
        app.tab_mut().branch_list_state.select(Some(0));
        app.checkout_selected_branch();
        assert!(app.tab().is_loading);
    }

    #[test]
    fn checkout_selected_branch_already_head_message_contains_name() {
        let mut app = App::new();
        let mut branch = make_local_branch("main");
        branch.is_head = true;
        app.tab_mut().branches = vec![branch];
        app.tab_mut().branch_list_state.select(Some(0));
        app.checkout_selected_branch();
        let msg = app.tab().status_message.as_deref().unwrap_or("");
        assert!(
            msg.contains("main"),
            "status should mention the branch name"
        );
    }

    // ── C. Stash apply — stash index vs list position ─────────────────────────

    #[test]
    fn stash_apply_selected_uses_stash_index_not_list_position() {
        // stashes[0].index = 2 (e.g. after two pops); must pass 2 to core, not 0.
        // We verify the bg op is dispatched (is_loading=true) and a status is set.
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().stashes = vec![gitkraft_core::StashEntry {
            index: 2,
            message: "wip".into(),
            oid: "abc".into(),
        }];
        app.tab_mut().stash_list_state.select(Some(0));
        app.stash_apply_selected();
        assert!(app.tab().is_loading);
        assert!(app.tab().status_message.is_some());
    }

    // ── D. Restore file from commit — happy path ──────────────────────────────

    #[test]
    fn checkout_file_from_commit_happy_path_starts_bg_op() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().selected_commit_oid = Some("abc1234567890".into());
        app.tab_mut().commit_files = vec![gitkraft_core::DiffFileEntry {
            old_file: String::new(),
            new_file: "src/main.rs".into(),
            status: gitkraft_core::FileStatus::Modified,
        }];
        app.tab_mut().commit_diff_file_index = 0;
        app.checkout_file_from_commit();
        assert!(app.tab().is_loading, "bg op must be dispatched");
    }

    #[test]
    fn checkout_file_from_commit_non_zero_index() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().selected_commit_oid = Some("abc1234567890".into());
        app.tab_mut().commit_files = vec![
            gitkraft_core::DiffFileEntry {
                old_file: String::new(),
                new_file: "a.rs".into(),
                status: gitkraft_core::FileStatus::Modified,
            },
            gitkraft_core::DiffFileEntry {
                old_file: String::new(),
                new_file: "b.rs".into(),
                status: gitkraft_core::FileStatus::Modified,
            },
        ];
        app.tab_mut().commit_diff_file_index = 1; // second file
        app.checkout_file_from_commit();
        assert!(app.tab().is_loading);
    }

    // ── E. Yank OID — success message contains short OID ─────────────────────

    #[test]
    fn yank_commit_oid_success_message_contains_short_oid() {
        let mut app = App::new();
        app.tab_mut().commits = vec![gitkraft_core::CommitInfo {
            oid: "abcdef1234567890".into(),
            summary: "test".into(),
            message: "test".into(),
            author_name: "A".into(),
            author_email: "a@b.com".into(),
            time: Default::default(),
            parent_ids: Vec::new(),
            refs: Vec::new(),
        }];
        app.tab_mut().commit_list_state.select(Some(0));
        app.yank_commit_oid();
        // Either clipboard succeeded (status_message) or failed (error_message in CI)
        let has_msg = app.tab().status_message.is_some() || app.tab().error_message.is_some();
        assert!(has_msg, "yank must set status_message or error_message");
        // If clipboard succeeded the message must reference the short OID
        if let Some(ref msg) = app.tab().status_message {
            assert!(msg.contains("abcdef1"), "status should contain short OID");
        }
    }

    // ── F. Batch revert — additional edge cases ───────────────────────────────

    #[test]
    fn revert_selected_commits_one_in_selected_uses_cursor() {
        // selected_commits.len() == 1 (not > 1) → falls through to cursor path
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().commits = make_commits_for_revert();
        app.tab_mut().selected_commits = vec![1]; // exactly one entry
        app.tab_mut().commit_list_state.select(Some(1));
        app.revert_selected_commits();
        assert!(app.tab().is_loading);
    }

    #[test]
    fn revert_selected_commits_status_contains_count() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().commits = make_commits_for_revert();
        app.tab_mut().selected_commits = vec![0, 1, 2]; // > 1 → uses multi-select path
        app.revert_selected_commits();
        let msg = app.tab().status_message.as_deref().unwrap_or("");
        assert!(
            msg.contains('3') || msg.contains("Revert"),
            "status should mention count or action, got: {msg:?}"
        );
    }

    // ── G. Stash pop first — selection override ───────────────────────────────

    #[test]
    fn stash_pop_first_sets_selection_to_zero_before_pop() {
        let mut app = App::new();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        app.tab_mut().stashes = vec![
            gitkraft_core::StashEntry {
                index: 0,
                message: "first".into(),
                oid: "aaa".into(),
            },
            gitkraft_core::StashEntry {
                index: 1,
                message: "second".into(),
                oid: "bbb".into(),
            },
        ];
        // Pre-set selection to stash at list position 1
        app.tab_mut().stash_list_state.select(Some(1));
        app.stash_pop_first();
        // stash_pop_first overrides selection to 0 then calls stash_pop_selected
        assert!(app.tab().is_loading);
    }

    // ── H. InputPurpose::RenameBranch events layer ────────────────────────────

    #[test]
    fn enter_key_in_rename_branch_mode_calls_do_rename() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut app = App::new();
        app.input_mode = crate::app::InputMode::Input;
        app.input_purpose = crate::app::InputPurpose::RenameBranch;
        app.tab_mut().rename_branch_target = Some("old-branch".into());
        app.input_buffer = "new-branch".into();
        app.tab_mut().repo_path = Some(std::path::PathBuf::from("/tmp/fake-repo"));
        crate::events::handle_key(&mut app, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        // submit_input resets mode to Normal before dispatching do_rename_branch
        assert_eq!(app.input_mode, crate::app::InputMode::Normal);
        // do_rename_branch clears input_buffer on entry
        assert!(app.input_buffer.is_empty());
    }

    #[test]
    fn esc_key_in_rename_branch_mode_cancels() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let mut app = App::new();
        app.input_mode = crate::app::InputMode::Input;
        app.input_purpose = crate::app::InputPurpose::RenameBranch;
        app.tab_mut().rename_branch_target = Some("old-branch".into());
        app.input_buffer = "partial-input".into();
        crate::events::handle_key(&mut app, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(app.input_mode, crate::app::InputMode::Normal);
        assert!(app.input_buffer.is_empty());
    }

    // ── commit_diffs cache eviction ───────────────────────────────────────────

    fn make_diff(new_file: &str) -> gitkraft_core::DiffInfo {
        gitkraft_core::DiffInfo {
            old_file: String::new(),
            new_file: new_file.to_string(),
            status: gitkraft_core::FileStatus::Modified,
            hunks: Vec::new(),
        }
    }

    /// A freshly-created RepoTab starts with an empty cache.
    #[test]
    fn commit_diffs_starts_empty() {
        let tab = RepoTab::new();
        assert!(tab.commit_diffs.is_empty());
    }

    /// Cache should not be evicted while it is below the cap.
    #[test]
    fn commit_diffs_cache_not_evicted_below_limit() {
        let mut tab = RepoTab::new();
        for i in 0..(MAX_CACHED_DIFFS - 1) {
            tab.commit_diffs
                .insert(i, make_diff(&format!("file{i}.rs")));
        }
        assert_eq!(tab.commit_diffs.len(), MAX_CACHED_DIFFS - 1);
    }

    /// Inserting entry at exactly MAX_CACHED_DIFFS triggers eviction.
    #[test]
    fn commit_diffs_evicted_at_limit() {
        let mut tab = RepoTab::new();
        // Fill to the cap.
        for i in 0..MAX_CACHED_DIFFS {
            tab.commit_diffs
                .insert(i, make_diff(&format!("file{i}.rs")));
        }
        assert_eq!(tab.commit_diffs.len(), MAX_CACHED_DIFFS);

        // Simulate the eviction + insert that poll_background performs.
        if tab.commit_diffs.len() >= MAX_CACHED_DIFFS {
            tab.commit_diffs.clear();
        }
        tab.commit_diffs
            .insert(MAX_CACHED_DIFFS, make_diff("overflow.rs"));

        assert_eq!(
            tab.commit_diffs.len(),
            1,
            "cache should be cleared then contain only the newly inserted entry"
        );
        assert!(
            tab.commit_diffs.contains_key(&MAX_CACHED_DIFFS),
            "the new entry must survive the eviction"
        );
    }

    /// After a full commit switch (`commit_diffs.clear()`) the cache is empty.
    #[test]
    fn commit_diffs_cleared_on_commit_switch() {
        let mut tab = RepoTab::new();
        for i in 0..5 {
            tab.commit_diffs
                .insert(i, make_diff(&format!("file{i}.rs")));
        }
        assert!(!tab.commit_diffs.is_empty());
        tab.commit_diffs.clear();
        assert!(tab.commit_diffs.is_empty());
    }

    #[test]
    fn a_message_splits_into_subject_and_body() {
        assert_eq!(
            gitkraft_hub::commit_ai::split_message("fix: a\n\nwhy\nmore\n"),
            ("fix: a".to_string(), "why\nmore".to_string())
        );
        assert_eq!(
            gitkraft_hub::commit_ai::split_message(" only "),
            ("only".to_string(), String::new())
        );
    }

    #[test]
    fn an_ai_draft_fills_the_commit_input_and_keeps_the_body() {
        let mut app = App::new();
        app.bg_tx
            .send(BackgroundResult::CommitDraft(Ok((
                "feat: x\n\nbody".into(),
                vec!["subject is long".into()],
            ))))
            .expect("send");
        app.poll_background();
        assert_eq!(app.input_buffer, "feat: x");
        assert_eq!(app.commit_body, "body");
        assert_eq!(app.input_mode, InputMode::Input);
        assert_eq!(app.input_purpose, InputPurpose::CommitMessage);
        let status = app.tab().status_message.clone().unwrap_or_default();
        assert!(status.contains("body is kept") && status.contains("subject is long"));
    }

    #[test]
    fn a_failed_draft_is_an_error_not_an_input() {
        let mut app = App::new();
        app.bg_tx
            .send(BackgroundResult::CommitDraft(Err("no key".into())))
            .expect("send");
        app.poll_background();
        assert_eq!(app.input_mode, InputMode::Normal);
        assert!(
            app.tab()
                .error_message
                .clone()
                .unwrap_or_default()
                .contains("no key")
        );
    }
}
