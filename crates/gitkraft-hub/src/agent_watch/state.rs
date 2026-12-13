//! The Agents view's state: scheduled CI-watching jobs, the repositories they pick from and the
//! latest reports. Everything here is plain data and file I/O on small files; the network work
//! (listing repositories, running a job) lives in each front-end.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::config::HarnessKind;
use super::schedule::Schedule;
use super::{AgentWatch, Job, Kind, Lease, Report, Store, due, local, next_run};
use chrono::NaiveDateTime;
use gitkraft_platforms::model::RepoInfo;

/// How often the in-app scheduler looks at the clock.
pub const TICK: Duration = Duration::from_secs(30);
/// Reports kept in memory per job (the bar chart shows these).
pub const HISTORY: usize = 14;

/// Which list the keys act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pane {
    /// The jobs.
    #[default]
    Jobs,
    /// The repositories of the selected job.
    Repos,
}

/// State of the Agents view.
#[derive(Debug)]
pub struct AgentsState {
    /// Where `agent-watch.toml` lives (None: nowhere, nothing is saved).
    pub dir: Option<PathBuf>,
    /// Where reports live.
    pub store: Option<Store>,
    /// The jobs.
    pub cfg: AgentWatch,
    /// Why the file could not be read.
    pub load_error: Option<String>,
    /// Selected job.
    pub row: usize,
    /// Which of the selected job's reports is shown (0: the latest).
    pub report_row: usize,
    /// Focused list.
    pub pane: Pane,
    /// Every repository the accounts can see, once loaded.
    pub repos: Option<Vec<RepoInfo>>,
    /// Accounts that could not be listed.
    pub repo_errors: Vec<String>,
    /// Selected repository (index into the shown ones).
    pub repo_row: usize,
    /// A listing is running.
    pub loading_repos: bool,
    /// The job that is running now.
    pub running: Option<String>,
    /// Run due jobs while this view's hub is open.
    pub auto: bool,
    /// Last time the scheduler looked at the clock.
    pub last_tick: Option<Instant>,
    /// The right to run the schedule (see [`Lease`]); only this instance starts due jobs.
    pub lease: Option<Lease>,
    /// Newest reports per job, newest first.
    pub history: BTreeMap<String, Vec<Report>>,
    /// The background service, as last looked at.
    pub service: Option<super::service::Status>,
}

impl Default for AgentsState {
    fn default() -> Self {
        Self {
            dir: None,
            store: None,
            cfg: AgentWatch::default(),
            load_error: None,
            row: 0,
            report_row: 0,
            pane: Pane::Jobs,
            repos: None,
            repo_errors: Vec::new(),
            repo_row: 0,
            loading_repos: false,
            running: None,
            auto: true,
            last_tick: None,
            lease: None,
            history: BTreeMap::new(),
            service: None,
        }
    }
}

impl AgentsState {
    /// State for the user's own config and data directories.
    #[must_use]
    pub fn system() -> Self {
        Self {
            dir: crate::commit_ai::global_dir(),
            store: Store::default_dir().map(Store::new),
            ..Self::default()
        }
    }

    /// State for explicit directories (tests).
    #[must_use]
    pub fn in_dirs(config: PathBuf, reports: PathBuf) -> Self {
        let mut me = Self {
            dir: Some(config),
            store: Some(Store::new(reports)),
            ..Self::default()
        };
        me.reload();
        me
    }

    /// Reads the jobs and the newest reports again.
    pub fn reload(&mut self) {
        if let Some(dir) = &self.dir {
            match AgentWatch::load(dir) {
                Ok(cfg) => {
                    self.cfg = cfg;
                    self.load_error = None;
                }
                Err(e) => self.load_error = Some(e),
            }
        }
        self.history = match &self.store {
            Some(s) => self
                .cfg
                .jobs
                .iter()
                .map(|j| {
                    let mut r = s.reports(&j.name);
                    r.truncate(HISTORY);
                    (j.name.clone(), r)
                })
                .collect(),
            None => BTreeMap::new(),
        };
        self.row = self.row.min(self.cfg.jobs.len().saturating_sub(1));
        self.refresh_service();
    }

    /// Looks at the background service again.
    pub fn refresh_service(&mut self) {
        self.service = self
            .store
            .as_ref()
            .map(|s| super::service::system_status(s.dir()));
    }

    /// The service in one line (`None` when nothing is stored).
    #[must_use]
    pub fn service_line(&self) -> Option<String> {
        self.service
            .as_ref()
            .map(|s| s.describe(chrono::Utc::now()))
    }

    /// A warning while routines would stop with the app: the service is off and some routine is
    /// enabled. `None` when nothing is at risk.
    #[must_use]
    pub fn service_warning(&self) -> Option<String> {
        (!self.service_on() && self.cfg.jobs.iter().any(|j| j.enabled)).then(|| {
            "Routines only run while GitKraft is open. Turn on the background service to run them when it is closed."
                .to_string()
        })
    }

    /// Is the background service on and ticking?
    #[must_use]
    pub fn service_on(&self) -> bool {
        self.service.as_ref().is_some_and(|s| s.installed)
    }

    /// Switches the background service on or off.
    ///
    /// # Errors
    /// See [`super::service::install`].
    pub fn set_service(&mut self, on: bool) -> Result<String, String> {
        let r = if on {
            super::service::system_install()
        } else {
            super::service::system_uninstall()
        };
        self.refresh_service();
        r
    }

    /// Reports nobody has opened yet that need attention.
    #[must_use]
    pub fn unseen(&self) -> usize {
        self.history
            .values()
            .filter_map(|h| h.first())
            .filter(|r| !r.seen && r.needs_you())
            .count()
    }

    /// The selected job.
    #[must_use]
    pub fn job(&self) -> Option<&Job> {
        self.cfg.jobs.get(self.row)
    }

    /// The newest report of the selected job.
    #[must_use]
    pub fn latest(&self) -> Option<&Report> {
        self.history.get(&self.job()?.name)?.first()
    }

    /// The report picked in the history of the selected job (the latest unless one was picked).
    #[must_use]
    pub fn shown_report(&self) -> Option<&Report> {
        let h = self.history.get(&self.job()?.name)?;
        h.get(self.report_row).or_else(|| h.first())
    }

    /// The repositories the selected job's filters and picks allow, and every other one after
    /// them, as `(repo, watched)`.
    #[must_use]
    pub fn shown_repos(&self) -> Vec<(&RepoInfo, bool)> {
        let (Some(job), Some(all)) = (self.job(), &self.repos) else {
            return Vec::new();
        };
        all.iter().map(|i| (i, job.projects.matches(i))).collect()
    }

    /// When the selected job runs next.
    #[must_use]
    pub fn next(&self, now: NaiveDateTime) -> Option<NaiveDateTime> {
        next_run(self.job()?, self.store.as_ref()?, now)
    }

    /// The first enabled job that is owed a run at `now`, when the scheduler may start one.
    #[must_use]
    pub fn owed(&self, now: NaiveDateTime) -> Option<String> {
        if !self.auto || self.running.is_some() || self.lease.is_none() {
            return None;
        }
        let store = self.store.as_ref()?;
        due(&self.cfg, store, now).first().map(|j| j.name.clone())
    }

    /// Is it time for the scheduler to look? Remembers that it did.
    pub fn tick_due(&mut self, at: Instant) -> bool {
        if self.last_tick.is_some_and(|t| at.duration_since(t) < TICK) {
            return false;
        }
        self.last_tick = Some(at);
        self.refresh_lease();
        true
    }

    /// Renews the schedule lease, or tries to take it when another instance let it go.
    pub fn refresh_lease(&mut self) {
        let Some(store) = &self.store else {
            self.lease = None;
            return;
        };
        if self.lease.as_ref().is_some_and(Lease::renew) {
            return;
        }
        self.lease = Lease::acquire(store.dir());
    }

    /// Does this instance run the schedule (rather than another open GitKraft)?
    #[must_use]
    pub fn runs_schedule(&self) -> bool {
        self.lease.is_some()
    }

    /// Moves the job selection.
    pub fn move_job(&mut self, delta: isize) {
        let n = self.cfg.jobs.len();
        if n > 0 {
            self.row = (self.row as isize + delta).clamp(0, n as isize - 1) as usize;
            self.repo_row = 0;
        }
    }

    /// Moves the repository selection.
    pub fn move_repo(&mut self, delta: isize) {
        let n = self.repos.as_ref().map_or(0, Vec::len);
        if n > 0 {
            self.repo_row = (self.repo_row as isize + delta).clamp(0, n as isize - 1) as usize;
        }
    }

    fn save(&self) -> Result<(), String> {
        match &self.dir {
            Some(dir) => self.cfg.save(dir),
            None => Ok(()),
        }
    }

    /// Changes the selected job with `f`, saves, and returns `say(job)` as the notice.
    fn change(
        &mut self,
        f: impl FnOnce(&mut Job),
        say: impl FnOnce(&Job) -> String,
    ) -> Result<String, String> {
        let job = self
            .cfg
            .jobs
            .get_mut(self.row)
            .ok_or("no job selected: press n to create one")?;
        f(job);
        let text = say(job);
        self.save()?;
        Ok(text)
    }

    /// Switches the selected job on or off.
    ///
    /// # Errors
    /// No job, or the file could not be saved.
    pub fn toggle_enabled(&mut self) -> Result<String, String> {
        self.change(
            |j| j.enabled = !j.enabled,
            |j| format!("{} {}", j.name, if j.enabled { "on" } else { "paused" }),
        )
    }

    /// The next common schedule.
    ///
    /// # Errors
    /// No job, or the file could not be saved.
    pub fn cycle_schedule(&mut self) -> Result<String, String> {
        self.change(Job::next_schedule, |j| format!("runs {}", j.schedule))
    }

    /// The next harness.
    ///
    /// # Errors
    /// No job, or the file could not be saved.
    pub fn cycle_harness(&mut self) -> Result<String, String> {
        self.change(
            |j| j.harness = j.harness.next(),
            |j| {
                if j.harness.headless() {
                    format!("harness: {}", j.harness.name())
                } else {
                    format!(
                        "harness: {} (opens the editor, no answer comes back)",
                        j.harness.name()
                    )
                }
            },
        )
    }

    /// The next visibility filter.
    ///
    /// # Errors
    /// No job, or the file could not be saved.
    pub fn cycle_visibility(&mut self) -> Result<String, String> {
        self.change(
            |j| j.projects.visibility = j.projects.visibility.next(),
            |j| format!("watching {} repositories", j.projects.visibility.name()),
        )
    }

    /// Cycles the host filter through "all forges" and each host seen in the repository list.
    ///
    /// # Errors
    /// No job, or the file could not be saved.
    pub fn cycle_host(&mut self) -> Result<String, String> {
        let mut hosts: Vec<String> = Vec::new();
        for i in self.repos.iter().flatten() {
            if !hosts.contains(&i.repo.host) {
                hosts.push(i.repo.host.clone());
            }
        }
        self.change(
            |j| {
                let now = j
                    .projects
                    .hosts
                    .first()
                    .and_then(|h| hosts.iter().position(|x| x == h));
                j.projects.hosts = match (j.projects.hosts.is_empty(), now) {
                    (true, _) => hosts.first().cloned().into_iter().collect(),
                    (false, Some(i)) => hosts.get(i + 1).cloned().into_iter().collect(),
                    (false, None) => Vec::new(),
                };
            },
            |j| {
                if j.projects.hosts.is_empty() {
                    "watching every forge".to_string()
                } else {
                    format!("watching {}", j.projects.hosts.join(", "))
                }
            },
        )
    }

    /// Flips one of the job's flags.
    ///
    /// # Errors
    /// No job, or the file could not be saved.
    pub fn flip(&mut self, flag: Flag) -> Result<String, String> {
        self.change(
            |j| match flag {
                Flag::Forks => j.projects.forks = !j.projects.forks,
                Flag::Archived => j.projects.archived = !j.projects.archived,
                Flag::Inbox => j.notify.inbox = !j.notify.inbox,
                Flag::System => j.notify.system = !j.notify.system,
            },
            |j| {
                let (name, on) = match flag {
                    Flag::Forks => ("forks", j.projects.forks),
                    Flag::Archived => ("archived repositories", j.projects.archived),
                    Flag::Inbox => ("inbox entries", j.notify.inbox),
                    Flag::System => ("system notification", j.notify.system),
                };
                format!("{name} {}", if on { "on" } else { "off" })
            },
        )
    }

    /// Applies `e` to the selected job, all or nothing.
    ///
    /// # Errors
    /// No job, a schedule or harness that is not valid, or the file could not be saved.
    pub fn edit(&mut self, e: &JobEdit) -> Result<String, String> {
        if let Some(t) = &e.schedule {
            Schedule::parse(t)?;
        }
        let harness = match &e.harness {
            Some(h) => Some(super::HarnessKind::parse(h).ok_or_else(|| {
                format!("unknown harness `{h}`: builtin, pi, copilot, vscode or zed")
            })?),
            None => None,
        };
        let text = |t: &Option<String>| t.as_ref().map(|x| x.trim().to_string());
        let non_empty = |x: String| (!x.is_empty()).then_some(x);
        self.change(
            |j| {
                if let Some(k) = e.kind {
                    j.kind = k;
                }
                if let Some(t) = &e.schedule {
                    let _ = j.set_schedule(t);
                }
                if let Some(h) = harness {
                    j.harness = h;
                }
                if let Some(t) = text(&e.description) {
                    j.description = non_empty(t);
                }
                if let Some(t) = text(&e.model) {
                    j.model = non_empty(t);
                }
                if let Some(t) = text(&e.prompt) {
                    j.prompt = non_empty(t);
                }
                if let Some(t) = text(&e.workdir) {
                    j.workdir = non_empty(t);
                }
            },
            |j| {
                if j.incomplete() {
                    format!(
                        "{} saved: a task needs instructions before it can run",
                        j.name
                    )
                } else {
                    format!("{} saved", j.name)
                }
            },
        )
    }

    /// Sets the schedule of the selected job to `text`, as typed.
    ///
    /// # Errors
    /// No job, a schedule that does not parse, or the file could not be saved.
    pub fn set_schedule(&mut self, text: &str) -> Result<String, String> {
        Schedule::parse(text)?;
        self.change(
            |j| {
                let _ = j.set_schedule(text);
            },
            |j| format!("runs {}", j.schedule),
        )
    }

    /// Sets what the selected routine does.
    ///
    /// # Errors
    /// No job, or the file could not be saved.
    pub fn set_kind(&mut self, kind: Kind) -> Result<String, String> {
        self.change(
            |j| j.kind = kind,
            |j| match j.kind {
                Kind::Ci => "watches CI".to_string(),
                Kind::Task => "runs your instructions".to_string(),
            },
        )
    }

    /// Sets the folder a task's agent starts in (empty: none).
    ///
    /// # Errors
    /// No job, or the file could not be saved.
    pub fn set_workdir(&mut self, text: &str) -> Result<String, String> {
        let t = text.trim().to_string();
        self.change(
            |j| j.workdir = (!t.is_empty()).then(|| t.clone()),
            |j| {
                format!(
                    "starts in {}",
                    j.workdir.as_deref().unwrap_or("a temp folder")
                )
            },
        )
    }

    /// Sets the line that says what the routine is for.
    ///
    /// # Errors
    /// No job, or the file could not be saved.
    pub fn set_description(&mut self, text: &str) -> Result<String, String> {
        let t = text.trim().to_string();
        self.change(
            |j| j.description = (!t.is_empty()).then(|| t.clone()),
            |_| "description saved".to_string(),
        )
    }

    /// Sets who runs the selected job and with which model in one go (an entry of
    /// [`crate::assistant::catalog`]).
    ///
    /// # Errors
    /// No job, or the file could not be saved.
    pub fn set_agent(
        &mut self,
        harness: HarnessKind,
        model: Option<String>,
    ) -> Result<String, String> {
        self.change(
            |j| {
                j.harness = harness;
                j.model = model.clone().filter(|m| !m.trim().is_empty());
            },
            |j| {
                format!(
                    "runs on {}{}",
                    j.harness.name(),
                    j.model
                        .as_deref()
                        .map(|m| format!(" · {m}"))
                        .unwrap_or_default()
                )
            },
        )
    }

    /// Sets the model of the selected job (empty: the harness default).
    ///
    /// # Errors
    /// No job, or the file could not be saved.
    pub fn set_model(&mut self, text: &str) -> Result<String, String> {
        let t = text.trim().to_string();
        self.change(
            |j| j.model = (!t.is_empty()).then(|| t.clone()),
            |j| format!("model: {}", j.model.as_deref().unwrap_or("harness default")),
        )
    }

    /// Replaces the selected job's instructions (empty: the built-in ones).
    ///
    /// # Errors
    /// No job, or the file could not be saved.
    pub fn set_prompt(&mut self, text: &str) -> Result<String, String> {
        let t = crate::review_ai::from_one_line(text.trim());
        self.change(
            |j| j.prompt = (!t.is_empty()).then(|| t.clone()),
            |j| {
                if j.prompt.is_some() {
                    "own instructions".to_string()
                } else {
                    "built-in instructions".to_string()
                }
            },
        )
    }

    /// The selected job's globs as the text [`AgentsState::set_globs`] reads.
    #[must_use]
    pub fn globs_text(&self) -> String {
        self.job().map_or_else(String::new, |j| {
            j.projects
                .include
                .iter()
                .cloned()
                .chain(j.projects.exclude.iter().map(|e| format!("!{e}")))
                .collect::<Vec<_>>()
                .join(" ")
        })
    }

    /// Sets the selected job's globs on `host/owner/name`: `a/** b/*`, with `!` for exclusions.
    ///
    /// # Errors
    /// No job, or the file could not be saved.
    pub fn set_globs(&mut self, text: &str) -> Result<String, String> {
        let (mut inc, mut exc) = (Vec::new(), Vec::new());
        for w in text.split_whitespace() {
            match w.strip_prefix('!') {
                Some(e) if !e.is_empty() => exc.push(e.to_string()),
                Some(_) => {}
                None => inc.push(w.to_string()),
            }
        }
        self.change(
            |j| {
                j.projects.include = inc.clone();
                j.projects.exclude = exc.clone();
            },
            |j| {
                format!(
                    "{} included, {} excluded patterns",
                    j.projects.include.len(),
                    j.projects.exclude.len()
                )
            },
        )
    }

    /// Creates a job with the defaults and selects it.
    ///
    /// # Errors
    /// The name is empty or taken, or the file could not be saved.
    pub fn add_job(&mut self, name: &str) -> Result<String, String> {
        self.add_routine(name, Kind::Ci)
    }

    /// Creates a routine of `kind` and selects it.
    ///
    /// # Errors
    /// The name is empty or taken, or the file could not be saved.
    pub fn add_routine(&mut self, name: &str, kind: Kind) -> Result<String, String> {
        let mut job = Job::new(name.trim(), "daily 08:00");
        job.kind = kind;
        self.cfg.add(job)?;
        self.row = self.cfg.jobs.len() - 1;
        self.save()?;
        self.reload();
        Ok(match kind {
            Kind::Ci => format!("added {}: pick its repositories, then run it", name.trim()),
            Kind::Task => format!(
                "added {}: write its instructions, pick its repositories, then run it",
                name.trim()
            ),
        })
    }

    /// Creates a routine from a starter (name `as_name`, or the starter's own, made unique).
    ///
    /// # Errors
    /// Unknown starter, or the file could not be saved.
    pub fn add_from_template(&mut self, template: &str, as_name: &str) -> Result<String, String> {
        let t =
            super::templates::find(template).ok_or_else(|| format!("no starter `{template}`"))?;
        let mut name = if as_name.trim().is_empty() {
            t.name.to_string()
        } else {
            as_name.trim().to_string()
        };
        let base = name.clone();
        let mut n = 2;
        while self.cfg.jobs.iter().any(|j| j.name == name) {
            name = format!("{base}-{n}");
            n += 1;
        }
        self.add_routine(&name, t.kind)?;
        self.edit(&JobEdit {
            schedule: Some(t.schedule.into()),
            prompt: (!t.prompt.is_empty()).then(|| t.prompt.into()),
            description: Some(t.about.into()),
            ..JobEdit::default()
        })?;
        Ok(format!(
            "added {name} from the starter: adjust it, pick repositories, then run"
        ))
    }

    /// Deletes the selected job (its reports stay on disk).
    ///
    /// # Errors
    /// No job, or the file could not be saved.
    pub fn delete_job(&mut self) -> Result<String, String> {
        let name = self.job().ok_or("no job selected")?.name.clone();
        self.cfg.remove(&name);
        self.save()?;
        self.reload();
        Ok(format!("removed {name}"))
    }

    /// Checks or unchecks the selected repository for the selected job.
    ///
    /// # Errors
    /// Nothing selected, the filters keep that repository out, or the file could not be saved.
    pub fn toggle_repo(&mut self) -> Result<String, String> {
        let info = self
            .repos
            .as_ref()
            .and_then(|r| r.get(self.repo_row))
            .cloned()
            .ok_or("no repository selected")?;
        let job = self.cfg.jobs.get_mut(self.row).ok_or("no job selected")?;
        let on = job.projects.toggle(&info)?;
        self.save()?;
        Ok(format!(
            "{} {}",
            info.repo.key(),
            if on { "watched" } else { "not watched" }
        ))
    }

    /// Narrows the job to exactly the repositories checked now.
    ///
    /// # Errors
    /// No job or no repository list, or the file could not be saved.
    pub fn only_checked(&mut self) -> Result<String, String> {
        let all = self
            .repos
            .clone()
            .ok_or("the repository list is still loading")?;
        let job = self.cfg.jobs.get_mut(self.row).ok_or("no job selected")?;
        let picked = job.projects.pick(&all);
        let n = picked.len();
        let keep: Vec<RepoInfo> = picked.into_iter().cloned().collect();
        job.projects.only(&keep.iter().collect::<Vec<_>>());
        self.save()?;
        Ok(format!(
            "only the {n} checked repositories; new repositories stay out until you check them"
        ))
    }

    /// Drops hand-picked repositories: whatever the filters allow.
    ///
    /// # Errors
    /// No job, or the file could not be saved.
    pub fn all_again(&mut self) -> Result<String, String> {
        self.change(
            |j| j.projects.all_again(),
            |_| "picks cleared: every repository the filters allow".into(),
        )
    }

    /// Marks the selected job's newest report as seen.
    pub fn mark_seen(&mut self) {
        let (Some(job), Some(store)) = (self.job(), &self.store) else {
            return;
        };
        let name = job.name.clone();
        if store.mark_seen(&name).is_ok()
            && let Some(r) = self.history.get_mut(&name).and_then(|h| h.first_mut())
        {
            r.seen = true;
        }
    }

    /// Text for "next run" and "last run" lines: `Mon 07:30` or `-`.
    #[must_use]
    pub fn when(t: Option<NaiveDateTime>) -> String {
        t.map_or("-".into(), |t| t.format("%a %H:%M").to_string())
    }

    /// The local start time of a report.
    #[must_use]
    pub fn started(r: &Report) -> NaiveDateTime {
        local(r.started)
    }
}

/// A switch on a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Flag {
    /// Watch forks.
    Forks,
    /// Watch archived repositories.
    Archived,
    /// Entries in GitKraft's inbox.
    Inbox,
    /// The system notification.
    System,
}

/// Several settings of the selected routine at once, as an editor form sends them; what is
/// `None` stays as it is, and nothing changes unless all of it is valid.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct JobEdit {
    /// What it does.
    pub kind: Option<Kind>,
    /// A line about what it is for (empty clears it).
    pub description: Option<String>,
    /// When it runs, as typed.
    pub schedule: Option<String>,
    /// `builtin`, `pi`, `copilot`, `vscode` or `zed`.
    pub harness: Option<String>,
    /// The model (empty: the harness default).
    pub model: Option<String>,
    /// The instructions, line breaks kept (empty: the built-in ones).
    pub prompt: Option<String>,
    /// The folder a task starts in (empty: none).
    pub workdir: Option<String>,
}

/// Everything a click or a form post can ask of the Agents view, so the GUI and the web page
/// share one dispatcher (the TUI maps its keys onto the same methods).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentAction {
    /// Select a job.
    SelectJob(usize),
    /// Check or uncheck repository `n` of the list for the selected job.
    CheckRepo(usize),
    /// Pause or resume the selected job.
    ToggleEnabled,
    /// Next schedule preset.
    NextSchedule,
    /// Next harness.
    NextHarness,
    /// Who runs the job and with which model: a harness name and its model (a provider is the
    /// `builtin` harness with a `<provider id>/<model>` model).
    SetAgent(String, Option<String>),
    /// Next visibility filter.
    NextVisibility,
    /// Next host filter.
    NextHost,
    /// Flip a switch.
    Flip(Flag),
    /// Set the model (empty: the harness default).
    SetModel(String),
    /// Show this report of the selected job's history (0: the latest).
    PickReport(usize),
    /// Replace the instructions (empty: the built-in ones; `⏎` in the text is a line break).
    SetPrompt(String),
    /// Set the include and exclude globs: words, with `!` in front of the ones to exclude.
    SetGlobs(String),
    /// Create a job with this name.
    AddJob(String),
    /// Delete the selected job.
    DeleteJob,
    /// Watch only the repositories checked now.
    OnlyChecked,
    /// Watch everything the filters allow.
    AllAgain,
    /// Switch the in-app scheduler.
    ToggleAuto,
    /// Change several settings of the selected routine at once.
    Edit(JobEdit),
    /// Create a routine from the starter of that name.
    FromTemplate(String),
    /// Set the schedule from text: `daily 08:00`, `mon-fri 07:30`, `every 6h`.
    SetSchedule(String),
    /// Set what the routine does.
    SetKind(Kind),
    /// Set the folder a task's agent starts in (empty: none).
    SetWorkdir(String),
    /// Set the line that says what the routine is for.
    SetDescription(String),
    /// Switch the background service (routines run with GitKraft closed) on or off.
    Service(bool),
}

impl AgentsState {
    /// Applies one action and says what happened.
    ///
    /// # Errors
    /// Whatever the underlying change reports: nothing selected, a filter in the way, a file
    /// that could not be saved.
    pub fn apply(&mut self, action: &AgentAction) -> Result<String, String> {
        match action {
            AgentAction::SelectJob(i) => {
                self.row = (*i).min(self.cfg.jobs.len().saturating_sub(1));
                self.repo_row = 0;
                self.report_row = 0;
                self.mark_seen();
                Ok(String::new())
            }
            AgentAction::CheckRepo(n) => {
                self.repo_row = *n;
                self.toggle_repo()
            }
            AgentAction::ToggleEnabled => self.toggle_enabled(),
            AgentAction::NextSchedule => self.cycle_schedule(),
            AgentAction::NextHarness => self.cycle_harness(),
            AgentAction::SetAgent(h, m) => match HarnessKind::parse(h) {
                Some(kind) => self.set_agent(kind, m.clone()),
                None => Err(format!("unknown harness `{h}`")),
            },
            AgentAction::NextVisibility => self.cycle_visibility(),
            AgentAction::NextHost => self.cycle_host(),
            AgentAction::Flip(f) => self.flip(*f),
            AgentAction::SetModel(m) => self.set_model(m),
            AgentAction::PickReport(i) => {
                self.report_row = *i;
                Ok(String::new())
            }
            AgentAction::SetPrompt(p) => self.set_prompt(p),
            AgentAction::SetGlobs(g) => self.set_globs(g),
            AgentAction::AddJob(n) => self.add_job(n),
            AgentAction::DeleteJob => self.delete_job(),
            AgentAction::OnlyChecked => self.only_checked(),
            AgentAction::AllAgain => self.all_again(),
            AgentAction::Edit(e) => self.edit(e),
            AgentAction::FromTemplate(t) => self.add_from_template(t, ""),
            AgentAction::SetSchedule(t) => self.set_schedule(t),
            AgentAction::SetKind(k) => self.set_kind(*k),
            AgentAction::SetWorkdir(t) => self.set_workdir(t),
            AgentAction::SetDescription(t) => self.set_description(t),
            AgentAction::Service(on) => self.set_service(*on),
            AgentAction::ToggleAuto => {
                self.auto = !self.auto;
                Ok(format!(
                    "scheduler {} while the app is open",
                    if self.auto { "on" } else { "off" }
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitkraft_platforms::RepoId;

    fn state(tmp: &tempfile::TempDir) -> AgentsState {
        let mut s = AgentsState::in_dirs(tmp.path().join("cfg"), tmp.path().join("reports"));
        s.reload();
        s
    }

    fn repo(owner: &str, name: &str, private: bool, host: &str) -> RepoInfo {
        RepoInfo {
            repo: RepoId::new(host, owner, name),
            private,
            ..RepoInfo::default()
        }
    }

    #[test]
    fn set_agent_sets_harness_and_model_together_and_rejects_unknown_ones() {
        let tmp = tempfile::tempdir().expect("tmp");
        let mut s = state(&tmp);
        s.add_job("oss").expect("add");
        s.apply(&AgentAction::SetAgent("pi".into(), Some("p/m".into())))
            .expect("set");
        let j = s.job().expect("job");
        assert_eq!(
            (j.harness, j.model.as_deref()),
            (HarnessKind::Pi, Some("p/m"))
        );
        s.apply(&AgentAction::SetAgent("builtin".into(), None))
            .expect("set");
        assert_eq!(s.job().expect("job").model, None);
        assert!(
            s.apply(&AgentAction::SetAgent("emacs".into(), None))
                .is_err()
        );
    }

    #[test]
    fn jobs_are_created_changed_saved_and_deleted() {
        let tmp = tempfile::tempdir().expect("tmp");
        let mut s = state(&tmp);
        assert!(s.cycle_schedule().is_err(), "no job yet");
        s.add_job("oss").expect("add");
        assert!(s.add_job("oss").is_err(), "names are unique");
        s.cycle_schedule().expect("schedule");
        s.cycle_harness().expect("harness");
        s.cycle_visibility().expect("visibility");
        s.flip(Flag::System).expect("flag");
        s.set_model("m/x").expect("model");
        s.toggle_enabled().expect("pause");
        // a fresh state reads what was saved
        let mut t = AgentsState::in_dirs(tmp.path().join("cfg"), tmp.path().join("reports"));
        t.reload();
        let j = t.job().expect("job");
        assert_eq!(
            (
                j.schedule.as_str(),
                j.harness.name(),
                j.enabled,
                j.notify.system
            ),
            ("mon-fri 07:30", "pi", false, false)
        );
        assert_eq!(j.projects.visibility.name(), "public");
        assert_eq!(j.model.as_deref(), Some("m/x"));
        t.delete_job().expect("delete");
        assert!(t.job().is_none());
        assert!(
            AgentWatch::load(&tmp.path().join("cfg"))
                .expect("file")
                .jobs
                .is_empty()
        );
    }

    #[test]
    fn the_repository_picker_checks_narrows_and_resets() {
        let tmp = tempfile::tempdir().expect("tmp");
        let mut s = state(&tmp);
        s.add_job("j").expect("add");
        s.repos = Some(vec![
            repo("me", "a", false, "github.com"),
            repo("me", "b", true, "github.com"),
            repo("me", "c", false, "codeberg.org"),
        ]);
        assert_eq!(s.shown_repos().iter().filter(|(_, w)| *w).count(), 3);
        s.repo_row = 1;
        assert!(s.toggle_repo().expect("off").contains("not watched"));
        assert_eq!(s.shown_repos().iter().filter(|(_, w)| *w).count(), 2);
        s.only_checked().expect("only");
        s.repo_row = 1;
        s.toggle_repo().expect("on again");
        assert_eq!(s.shown_repos().iter().filter(|(_, w)| *w).count(), 3);
        s.all_again().expect("reset");
        assert!(s.job().expect("job").projects.include.is_empty());
        // hosts cycle through the ones seen, then back to all
        assert!(s.cycle_host().expect("h1").contains("github.com"));
        assert!(s.cycle_host().expect("h2").contains("codeberg.org"));
        assert!(s.cycle_host().expect("h3").contains("every forge"));
    }

    #[test]
    fn a_filtered_out_repository_explains_instead_of_changing_the_file() {
        let tmp = tempfile::tempdir().expect("tmp");
        let mut s = state(&tmp);
        s.add_job("j").expect("add");
        s.cycle_visibility().expect("public");
        s.repos = Some(vec![repo("me", "secret", true, "github.com")]);
        assert!(s.toggle_repo().is_err_and(|e| e.contains("public")));
        assert!(s.job().expect("job").projects.include.is_empty());
    }

    #[test]
    fn the_scheduler_looks_at_the_clock_twice_a_minute_and_skips_paused_jobs() {
        let tmp = tempfile::tempdir().expect("tmp");
        let mut s = state(&tmp);
        s.add_job("j").expect("add");
        let now = NaiveDateTime::parse_from_str("2026-03-03 09:00", "%Y-%m-%d %H:%M").expect("t");
        assert!(
            s.owed(now).is_none(),
            "no lease yet: not this instance's to run"
        );
        s.refresh_lease();
        assert!(s.runs_schedule());
        assert_eq!(s.owed(now).as_deref(), Some("j"), "never ran: owed");
        let mut other = state(&tmp);
        other.add_job("j").ok();
        other.refresh_lease();
        assert!(
            !other.runs_schedule() && other.owed(now).is_none(),
            "a second instance on the same data does not run the schedule"
        );
        s.running = Some("j".into());
        assert!(s.owed(now).is_none(), "one run at a time");
        s.running = None;
        s.auto = false;
        assert!(s.owed(now).is_none(), "auto off");
        s.auto = true;
        s.toggle_enabled().expect("pause");
        assert!(s.owed(now).is_none(), "paused");
        let t0 = Instant::now();
        assert!(s.tick_due(t0));
        assert!(!s.tick_due(t0 + Duration::from_secs(5)));
        assert!(s.tick_due(t0 + TICK));
    }

    #[test]
    fn actions_drive_the_same_changes_as_the_methods() {
        let tmp = tempfile::tempdir().expect("tmp");
        let mut a = AgentsState::in_dirs(tmp.path().join("c"), tmp.path().join("r"));
        a.repos = Some(vec![RepoInfo {
            repo: RepoId::new("github.com", "me", "x"),
            ..RepoInfo::default()
        }]);
        assert!(a.apply(&AgentAction::DeleteJob).is_err());
        assert!(a.apply(&AgentAction::AddJob("  ".into())).is_err());
        assert!(
            a.cfg.jobs.is_empty(),
            "a refused name leaves nothing behind"
        );
        a.apply(&AgentAction::AddJob("j".into())).expect("add");
        a.apply(&AgentAction::NextSchedule).expect("sched");
        assert_eq!(a.job().expect("job").schedule, "mon-fri 07:30");
        a.apply(&AgentAction::CheckRepo(0)).expect("check");
        assert_eq!(a.job().expect("job").projects.exclude, ["github.com/me/x"]);
        a.apply(&AgentAction::Flip(Flag::System)).expect("flag");
        assert!(!a.job().expect("job").notify.system);
        a.apply(&AgentAction::SetModel(" m ".into()))
            .expect("model");
        assert_eq!(a.job().expect("job").model.as_deref(), Some("m"));
        a.apply(&AgentAction::SetPrompt("look ⏎ close".into()))
            .expect("prompt");
        assert!(
            a.job()
                .expect("job")
                .prompt
                .as_deref()
                .is_some_and(|p| p.contains('\n'))
        );
        a.apply(&AgentAction::SetPrompt(String::new()))
            .expect("clear");
        assert!(a.job().expect("job").prompt.is_none());
        a.apply(&AgentAction::SetGlobs("github.com/me/** !*/*/old".into()))
            .expect("globs");
        assert_eq!(a.globs_text(), "github.com/me/** !*/*/old");
        assert!(a.shown_report().is_none(), "no reports yet");
        a.apply(&AgentAction::PickReport(7)).expect("pick");
        a.apply(&AgentAction::SelectJob(0)).expect("select");
        assert_eq!(a.report_row, 0, "choosing a job shows its latest report");
        assert!(a.apply(&AgentAction::ToggleAuto).is_ok() && !a.auto);
        a.apply(&AgentAction::DeleteJob).expect("del");
        assert!(a.job().is_none());
    }

    #[test]
    fn an_edit_is_all_or_nothing_and_a_task_says_it_needs_instructions() {
        let tmp = tempfile::tempdir().expect("tmp");
        let mut s = state(&tmp);
        s.add_routine("digest", Kind::Task).expect("add");
        let msg = s
            .edit(&JobEdit {
                schedule: Some("weekdays 08:15".into()),
                harness: Some("pi".into()),
                ..JobEdit::default()
            })
            .expect("edit");
        assert!(msg.contains("needs instructions"), "{msg}");
        let bad = s.edit(&JobEdit {
            schedule: Some("every 6h".into()),
            harness: Some("emacs".into()),
            ..JobEdit::default()
        });
        assert!(bad.is_err());
        assert_eq!(
            s.job().expect("job").schedule,
            "weekdays 08:15",
            "nothing changed"
        );
        s.apply(&AgentAction::Edit(JobEdit {
            prompt: Some("  Summarise\nyesterday ".into()),
            workdir: Some("/tmp".into()),
            ..JobEdit::default()
        }))
        .expect("apply");
        let mut t = AgentsState::in_dirs(tmp.path().join("cfg"), tmp.path().join("reports"));
        t.reload();
        let j = t.job().expect("job");
        assert_eq!(j.kind, Kind::Task);
        assert_eq!(j.prompt.as_deref(), Some("Summarise\nyesterday"));
        assert_eq!(j.workdir.as_deref(), Some("/tmp"));
        assert!(!j.incomplete());
        assert!(s.set_schedule("whenever").is_err());
    }
}
