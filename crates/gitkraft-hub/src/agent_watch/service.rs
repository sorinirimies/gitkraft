//! The background service: what makes routines run while no GitKraft is open.
//!
//! A tick every minute starts `gitkraft-tui agents run-due`, which runs what is owed and notes
//! the time in [`TICK_FILE`], so any front-end can say whether the service is alive. launchd on
//! macOS, a systemd user timer on Linux, `schtasks` on Windows. No admin rights anywhere.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};

use super::harness::Exec;

/// The launchd label and the base name of the Linux units and the Windows task.
pub const LABEL: &str = "io.github.sorinirimies.gitkraft.agents";
const LINUX_UNIT: &str = "gitkraft-agents";
const WINDOWS_TASK: &str = "GitKraftAgents";
/// Written by every tick under the reports folder.
pub const TICK_FILE: &str = "service-tick";
/// A tick older than this means the service is not running.
pub const ALIVE_FOR: chrono::Duration = chrono::Duration::seconds(150);

/// Where things stand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// The service files are in place.
    pub installed: bool,
    /// The last time a tick ran (the service or a hand-run `agents run-due`).
    pub last_tick: Option<DateTime<Utc>>,
    /// The program a tick starts, when one was found.
    pub runner: Option<PathBuf>,
}

impl Status {
    /// Is a tick recent enough that the service is running?
    #[must_use]
    pub fn alive(&self, now: DateTime<Utc>) -> bool {
        self.last_tick.is_some_and(|t| now - t <= ALIVE_FOR)
    }

    /// One line for any front-end.
    #[must_use]
    pub fn describe(&self, now: DateTime<Utc>) -> String {
        match (self.installed, self.alive(now), self.last_tick) {
            (true, true, _) => {
                "Background service on: routines run even when GitKraft is closed".into()
            }
            (true, false, Some(t)) => format!(
                "Background service installed but silent since {}: reinstall it",
                t.with_timezone(&chrono::Local).format("%d %b %H:%M")
            ),
            (true, false, None) => {
                "Background service installed, waiting for its first tick".into()
            }
            (false, _, _) => {
                "Background service off: routines run only while GitKraft is open".into()
            }
        }
    }
}

/// The path a tick is recorded at.
#[must_use]
pub fn tick_path(reports: &Path) -> PathBuf {
    reports.join(TICK_FILE)
}

/// Notes that a tick ran now.
pub fn record_tick(reports: &Path, now: DateTime<Utc>) {
    let _ = std::fs::create_dir_all(reports);
    let _ = std::fs::write(tick_path(reports), now.to_rfc3339());
}

/// The last recorded tick.
#[must_use]
pub fn last_tick(reports: &Path) -> Option<DateTime<Utc>> {
    let t = std::fs::read_to_string(tick_path(reports)).ok()?;
    DateTime::parse_from_rfc3339(t.trim())
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

/// The program a tick should start: `gitkraft-tui` next to this one, or on the `PATH`.
#[must_use]
pub fn find_runner() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "gitkraft-tui.exe"
    } else {
        "gitkraft-tui"
    };
    let me = std::env::current_exe().ok();
    if let Some(me) = &me {
        if me.file_name().and_then(|n| n.to_str()) == Some(name) {
            return Some(me.clone());
        }
        let sibling = me.with_file_name(name);
        if sibling.is_file() {
            return Some(sibling);
        }
    }
    std::env::var_os("PATH").and_then(|p| {
        std::env::split_paths(&p)
            .map(|d| d.join(name))
            .find(|c| c.is_file())
    })
}

/// A `PATH` the service runs with: the one now, plus where agents and forge tools usually are
/// (launchd and systemd start with almost nothing).
#[must_use]
pub fn service_path(home: &Path, current: &str) -> String {
    let mut parts: Vec<String> = current
        .split(if cfg!(windows) { ';' } else { ':' })
        .filter(|p| !p.is_empty())
        .map(String::from)
        .collect();
    for extra in [
        "/opt/homebrew/bin".to_string(),
        "/usr/local/bin".to_string(),
        home.join(".cargo/bin").display().to_string(),
        home.join(".local/bin").display().to_string(),
        home.join(".bun/bin").display().to_string(),
        "/usr/bin".to_string(),
        "/bin".to_string(),
    ] {
        if !parts.contains(&extra) {
            parts.push(extra);
        }
    }
    parts.join(":")
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The service files for `os`: path relative to the home folder, and content.
#[must_use]
pub fn files(os: &str, exe: &str, path: &str) -> Vec<(String, String)> {
    match os {
        "macos" => vec![(
            format!("Library/LaunchAgents/{LABEL}.plist"),
            format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>Label</key><string>{LABEL}</string>\n  <key>ProgramArguments</key>\n  <array><string>{}</string><string>agents</string><string>run-due</string></array>\n  <key>EnvironmentVariables</key>\n  <dict><key>PATH</key><string>{}</string></dict>\n  <key>StartInterval</key><integer>60</integer>\n  <key>RunAtLoad</key><true/>\n  <key>ProcessType</key><string>Background</string>\n</dict>\n</plist>\n",
                xml(exe),
                xml(path)
            ),
        )],
        "linux" => vec![
            (
                format!(".config/systemd/user/{LINUX_UNIT}.service"),
                format!(
                    "[Unit]\nDescription=GitKraft routines tick\n\n[Service]\nType=oneshot\nEnvironment=\"PATH={path}\"\nExecStart=\"{exe}\" agents run-due\n"
                ),
            ),
            (
                format!(".config/systemd/user/{LINUX_UNIT}.timer"),
                "[Unit]\nDescription=GitKraft routines every minute\n\n[Timer]\nOnBootSec=1min\nOnUnitActiveSec=1min\nPersistent=true\n\n[Install]\nWantedBy=timers.target\n".into(),
            ),
        ],
        _ => Vec::new(),
    }
}

fn exists(os: &str, home: &Path) -> bool {
    match os {
        "windows" => false,
        _ => files(os, "x", "")
            .first()
            .is_some_and(|(rel, _)| home.join(rel).is_file()),
    }
}

/// Where the service stands. `windows_installed` is what the caller knows of the scheduled task.
#[must_use]
pub fn status(os: &str, home: &Path, reports: &Path, windows_installed: bool) -> Status {
    Status {
        installed: if os == "windows" {
            windows_installed
        } else {
            exists(os, home)
        },
        last_tick: last_tick(reports),
        runner: find_runner(),
    }
}

/// The commands that load the service, in order.
#[must_use]
pub fn load_commands(os: &str, home: &Path, exe: &str, uid: &str) -> Vec<(String, Vec<String>)> {
    let s = |v: &[&str]| v.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
    match os {
        "macos" => {
            let plist = home.join(format!("Library/LaunchAgents/{LABEL}.plist"));
            vec![
                // Out first, so a reinstall picks up a changed file.
                (
                    "launchctl".into(),
                    s(&["bootout", &format!("gui/{uid}/{LABEL}")]),
                ),
                (
                    "launchctl".into(),
                    vec![
                        "bootstrap".into(),
                        format!("gui/{uid}"),
                        plist.display().to_string(),
                    ],
                ),
            ]
        }
        "linux" => vec![
            ("systemctl".into(), s(&["--user", "daemon-reload"])),
            (
                "systemctl".into(),
                s(&["--user", "enable", "--now", &format!("{LINUX_UNIT}.timer")]),
            ),
        ],
        "windows" => vec![(
            "schtasks".into(),
            vec![
                "/Create".into(),
                "/F".into(),
                "/SC".into(),
                "MINUTE".into(),
                "/MO".into(),
                "1".into(),
                "/TN".into(),
                WINDOWS_TASK.into(),
                "/TR".into(),
                format!("\"{exe}\" agents run-due"),
            ],
        )],
        _ => Vec::new(),
    }
}

/// The commands that stop the service.
#[must_use]
pub fn unload_commands(os: &str, uid: &str) -> Vec<(String, Vec<String>)> {
    let s = |v: &[&str]| v.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
    match os {
        "macos" => vec![(
            "launchctl".into(),
            s(&["bootout", &format!("gui/{uid}/{LABEL}")]),
        )],
        "linux" => vec![(
            "systemctl".into(),
            s(&["--user", "disable", "--now", &format!("{LINUX_UNIT}.timer")]),
        )],
        "windows" => vec![(
            "schtasks".into(),
            s(&["/Delete", "/F", "/TN", WINDOWS_TASK]),
        )],
        _ => Vec::new(),
    }
}

/// Writes the service files and loads them.
///
/// # Errors
/// No `gitkraft-tui` to run, a file that cannot be written, or a load command that fails.
pub fn install(
    os: &str,
    home: &Path,
    exe: &Path,
    current_path: &str,
    uid: &str,
    exec: &dyn Exec,
) -> Result<String, String> {
    let exe_s = exe.display().to_string();
    for (rel, body) in files(os, &exe_s, &service_path(home, current_path)) {
        let p = home.join(rel);
        gitkraft_settings::files::write_atomic(&p, &body).map_err(|e| e.to_string())?;
    }
    let mut last_err = None;
    for (i, (prog, args)) in load_commands(os, home, &exe_s, uid).iter().enumerate() {
        // The first launchctl call (bootout) fails when nothing was loaded: fine.
        if let Err(e) = exec.run(prog, args)
            && !(os == "macos" && i == 0)
        {
            last_err = Some(e);
            break;
        }
    }
    match last_err {
        Some(e) => Err(e),
        None => Ok(format!(
            "Background service on: {exe_s} agents run-due every minute"
        )),
    }
}

/// Stops the service and removes its files.
///
/// # Errors
/// A file that cannot be removed.
pub fn uninstall(os: &str, home: &Path, uid: &str, exec: &dyn Exec) -> Result<String, String> {
    for (prog, args) in unload_commands(os, uid) {
        let _ = exec.run(&prog, &args);
    }
    for (rel, _) in files(os, "x", "") {
        let p = home.join(rel);
        if p.is_file() {
            std::fs::remove_file(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        }
    }
    Ok("Background service off".into())
}

/// The user id launchd wants in `gui/<uid>`.
#[must_use]
pub fn uid() -> String {
    std::process::Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "501".into())
}

/// Windows has no files to look at: ask `schtasks`.
#[must_use]
pub fn windows_task_exists(exec: &dyn Exec) -> bool {
    exec.run(
        "schtasks",
        &["/Query".into(), "/TN".into(), WINDOWS_TASK.into()],
    )
    .is_ok()
}

/// [`status`] for this machine.
#[must_use]
pub fn system_status(reports: &Path) -> Status {
    let os = std::env::consts::OS;
    let home = dirs::home_dir().unwrap_or_default();
    let win = os == "windows" && windows_task_exists(&super::harness::SystemExec);
    status(os, &home, reports, win)
}

/// [`install`] for this machine, running the tick from [`find_runner`].
///
/// # Errors
/// See [`install`]; also when `gitkraft-tui` cannot be found.
pub fn system_install() -> Result<String, String> {
    let exe = find_runner()
        .ok_or("gitkraft-tui not found next to this program or on the PATH: install it first")?;
    let home = dirs::home_dir().ok_or("no home folder")?;
    install(
        std::env::consts::OS,
        &home,
        &exe,
        &std::env::var("PATH").unwrap_or_default(),
        &uid(),
        &super::harness::SystemExec,
    )
}

/// [`uninstall`] for this machine.
///
/// # Errors
/// See [`uninstall`].
pub fn system_uninstall() -> Result<String, String> {
    let home = dirs::home_dir().ok_or("no home folder")?;
    uninstall(
        std::env::consts::OS,
        &home,
        &uid(),
        &super::harness::SystemExec,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_watch::harness::ScriptedExec;

    #[test]
    fn the_files_run_agents_run_due_with_a_path_that_finds_the_agents() {
        let mac = files("macos", "/bin/gk", "/opt/homebrew/bin:/usr/bin");
        assert!(mac[0].0.ends_with(&format!("{LABEL}.plist")));
        assert!(mac[0].1.contains("<string>run-due</string>"));
        assert!(mac[0].1.contains("/opt/homebrew/bin:/usr/bin"));
        assert!(mac[0].1.contains("<integer>60</integer>"));
        let linux = files("linux", "/bin/gk", "/usr/bin");
        assert!(linux[0].1.contains("ExecStart=\"/bin/gk\" agents run-due"));
        assert!(linux[0].1.contains("Environment=\"PATH=/usr/bin\""));
        assert!(linux[1].1.contains("OnUnitActiveSec=1min"));
        assert!(files("windows", "x", "").is_empty());
    }

    #[test]
    fn the_service_path_keeps_yours_and_adds_the_usual_places_once() {
        let p = service_path(Path::new("/home/me"), "/usr/bin:/custom");
        let parts: Vec<_> = p.split(':').collect();
        assert_eq!(parts[..2], ["/usr/bin", "/custom"]);
        assert!(parts.contains(&"/opt/homebrew/bin") && parts.contains(&"/home/me/.cargo/bin"));
        assert_eq!(parts.iter().filter(|x| **x == "/usr/bin").count(), 1);
    }

    #[test]
    fn install_writes_the_files_loads_them_and_uninstall_undoes_it() {
        let home = tempfile::tempdir().expect("tmp");
        let exec = ScriptedExec::default();
        let msg = install(
            "linux",
            home.path(),
            Path::new("/bin/gk"),
            "/usr/bin",
            "1000",
            &exec,
        )
        .expect("install");
        assert!(msg.contains("every minute"));
        assert!(exists("linux", home.path()));
        let calls = exec.calls.lock().expect("calls").clone();
        assert_eq!(calls[0], "systemctl --user daemon-reload");
        assert_eq!(
            calls[1],
            "systemctl --user enable --now gitkraft-agents.timer"
        );
        uninstall("linux", home.path(), "1000", &exec).expect("uninstall");
        assert!(!exists("linux", home.path()));
    }

    #[test]
    fn a_failing_load_is_reported_and_macos_ignores_the_first_bootout() {
        let home = tempfile::tempdir().expect("tmp");
        let exec = ScriptedExec {
            reply: Err("launchctl failed: no".into()),
            ..ScriptedExec::default()
        };
        assert!(install("macos", home.path(), Path::new("/bin/gk"), "", "501", &exec).is_err());
        // Linux: the first failing command stops it.
        assert!(install("linux", home.path(), Path::new("/bin/gk"), "", "1", &exec).is_err());
    }

    #[test]
    fn a_tick_makes_the_service_alive_for_a_while() {
        let tmp = tempfile::tempdir().expect("tmp");
        let now = Utc::now();
        let off = status("linux", tmp.path(), tmp.path(), false);
        assert!(!off.installed && !off.alive(now) && off.describe(now).contains("off"));
        record_tick(tmp.path(), now);
        let on = Status {
            installed: true,
            last_tick: last_tick(tmp.path()),
            runner: None,
        };
        assert!(on.alive(now + chrono::Duration::seconds(60)));
        assert!(!on.alive(now + chrono::Duration::minutes(10)));
        assert!(on.describe(now).contains("closed"));
        assert!(
            on.describe(now + chrono::Duration::minutes(10))
                .contains("silent")
        );
    }
}
