//! Agent mode, inside GitKraft: the model does not get one prompt, it gets read-only tools over
//! the repository (the staged diff of a file, recent commits, a file's lines, a file list) and
//! asks for what it needs, step by step, until it answers. No program outside GitKraft is
//! involved: the loop, the tools and the HTTP calls are all here. The tools cannot write, run
//! commands or leave the repository, and everything they return is redacted.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::ai::{AiError, redact};

/// Most model turns before the loop gives up.
pub const MAX_STEPS: usize = 8;
const MAX_TOOL_CHARS: usize = 8_000;

/// A tool the model may call.
#[derive(Debug, Clone, Copy)]
pub struct ToolSpec {
    /// Name the model calls.
    pub name: &'static str,
    /// What it does, for the model.
    pub about: &'static str,
    /// JSON schema of the arguments.
    pub schema: &'static str,
}

/// The repository tools.
pub const TOOLS: [ToolSpec; 4] = [
    ToolSpec {
        name: "staged_diff",
        about: "The staged diff of one file (path), or of everything when path is empty.",
        schema: r#"{"type":"object","properties":{"path":{"type":"string"}}}"#,
    },
    ToolSpec {
        name: "recent_commits",
        about: "Subject and body of the last n commits (default 8, at most 30).",
        schema: r#"{"type":"object","properties":{"n":{"type":"integer"}}}"#,
    },
    ToolSpec {
        name: "read_file",
        about: "Lines of a tracked file in the working tree (start and end are 1-based, at most 200 lines).",
        schema: r#"{"type":"object","properties":{"path":{"type":"string"},"start":{"type":"integer"},"end":{"type":"integer"}},"required":["path"]}"#,
    },
    ToolSpec {
        name: "list_files",
        about: "Tracked files under a folder (empty: the root), at most 200.",
        schema: r#"{"type":"object","properties":{"dir":{"type":"string"}}}"#,
    },
];

/// One call the model made.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    /// The provider's id for this call.
    pub id: String,
    /// Tool name.
    pub name: String,
    /// Arguments.
    pub args: Value,
}

/// One entry of the conversation.
#[derive(Debug, Clone, PartialEq)]
pub enum Msg {
    /// The task.
    User(String),
    /// What the model said, with the tools it called.
    Assistant(String, Vec<ToolCall>),
    /// What a tool returned (call id, name, text).
    Result(String, String, String),
}

/// What the model did in one turn.
#[derive(Debug, Clone, PartialEq)]
pub enum Turn {
    /// The final answer.
    Answer(String),
    /// It wants these tools run first (with any text it said).
    Calls(String, Vec<ToolCall>),
}

/// A model that can call tools.
pub trait ToolLlm: Send + Sync {
    /// One turn over `history`.
    fn turn(
        &self,
        system: &str,
        history: &[Msg],
        tools: &[ToolSpec],
    ) -> impl std::future::Future<Output = Result<Turn, AiError>> + Send;
}

/// Runs the loop: ask, run the tools asked for, ask again, until an answer or [`MAX_STEPS`].
///
/// # Errors
/// The model call fails, or it never answers.
pub async fn run(
    llm: &impl ToolLlm,
    repo: &Path,
    system: &str,
    task: &str,
    on_step: &(dyn Fn(&str) + Send + Sync),
) -> Result<String, AiError> {
    let mut history = vec![Msg::User(task.to_string())];
    for _ in 0..MAX_STEPS {
        match llm.turn(system, &history, &TOOLS).await? {
            Turn::Answer(t) => return Ok(t),
            Turn::Calls(text, calls) => {
                history.push(Msg::Assistant(text, calls.clone()));
                for c in calls {
                    on_step(&format!("{} {}", c.name, c.args));
                    let dir = repo.to_path_buf();
                    let (name, args) = (c.name.clone(), c.args.clone());
                    let out = crate::wiki_git::blocking(move || execute(&dir, &name, &args))
                        .await
                        .unwrap_or_else(|e| format!("error: {e}"));
                    history.push(Msg::Result(c.id, c.name, out));
                }
            }
        }
    }
    // Out of turns: ask once more with no tools, so there is always an answer.
    match llm.turn(system, &history, &[]).await? {
        Turn::Answer(t) | Turn::Calls(t, _) if !t.trim().is_empty() => Ok(t),
        _ => Err(AiError::Transport("the model never gave an answer".into())),
    }
}

/// Runs one tool. Errors come back as text for the model to read.
#[must_use]
pub fn execute(repo: &Path, name: &str, args: &Value) -> String {
    let out = match name {
        "staged_diff" => staged_diff(repo, args["path"].as_str().unwrap_or("")),
        "recent_commits" => recent_commits(repo, args["n"].as_u64().unwrap_or(8).clamp(1, 30)),
        "read_file" => read_file(
            repo,
            args["path"].as_str().unwrap_or(""),
            args["start"].as_u64().unwrap_or(1),
            args["end"].as_u64(),
        ),
        "list_files" => list_files(repo, args["dir"].as_str().unwrap_or("")),
        other => Err(format!("no tool `{other}`")),
    };
    let text = out.unwrap_or_else(|e| format!("error: {e}"));
    let mut text = redact(&text);
    if text.chars().count() > MAX_TOOL_CHARS {
        text = text.chars().take(MAX_TOOL_CHARS).collect::<String>() + "\n[cut]";
    }
    text
}

fn open(repo: &Path) -> Result<git2::Repository, String> {
    git2::Repository::discover(repo).map_err(|e| e.to_string())
}

/// A repository-relative path that stays inside the repository.
fn clean(rel: &str) -> Result<PathBuf, String> {
    let p = Path::new(rel.trim_start_matches("./"));
    // `has_root` also catches `/etc/passwd` on Windows, where it is not `is_absolute`.
    if p.is_absolute()
        || p.has_root()
        || p.components().any(|c| {
            matches!(
                c,
                std::path::Component::ParentDir | std::path::Component::Prefix(_)
            )
        })
    {
        return Err("paths are relative to the repository root and stay inside it".into());
    }
    Ok(p.to_path_buf())
}

fn staged_diff(repo: &Path, path: &str) -> Result<String, String> {
    let r = open(repo)?;
    let head = r.head().ok().and_then(|h| h.peel_to_tree().ok());
    let mut o = git2::DiffOptions::new();
    if !path.is_empty() {
        o.pathspec(clean(path)?).map_err(|e| e.to_string())?;
    }
    let diff = r
        .diff_tree_to_index(head.as_ref(), None, Some(&mut o))
        .map_err(|e| e.to_string())?;
    let mut out = String::new();
    diff.print(git2::DiffFormat::Patch, |_, _, l| {
        if matches!(l.origin(), '+' | '-' | ' ') {
            out.push(l.origin());
        }
        out.push_str(&String::from_utf8_lossy(l.content()));
        true
    })
    .map_err(|e| e.to_string())?;
    Ok(if out.is_empty() {
        "nothing staged there".into()
    } else {
        out
    })
}

fn recent_commits(repo: &Path, n: u64) -> Result<String, String> {
    let r = open(repo)?;
    let mut w = r.revwalk().map_err(|e| e.to_string())?;
    w.push_head().map_err(|e| e.to_string())?;
    let mut out = String::new();
    for id in w.take(n as usize).filter_map(Result::ok) {
        if let Ok(c) = r.find_commit(id) {
            out.push_str(&format!("- {}\n", c.message().unwrap_or("").trim()));
        }
    }
    Ok(out)
}

fn read_file(repo: &Path, path: &str, start: u64, end: Option<u64>) -> Result<String, String> {
    let r = open(repo)?;
    let root = r.workdir().ok_or("a bare repository has no files")?;
    let rel = clean(path)?;
    let tracked = r
        .index()
        .map_err(|e| e.to_string())?
        .get_path(&rel, 0)
        .is_some();
    if !tracked {
        return Err("only tracked files can be read".into());
    }
    let text = std::fs::read_to_string(root.join(&rel)).map_err(|e| e.to_string())?;
    let start = start.max(1) as usize;
    let end = end.map_or(start + 199, |e| (e as usize).min(start + 199));
    Ok(text
        .lines()
        .enumerate()
        .skip(start - 1)
        .take(end + 1 - start)
        .map(|(i, l)| format!("{:>5} {l}\n", i + 1))
        .collect())
}

fn list_files(repo: &Path, dir: &str) -> Result<String, String> {
    let r = open(repo)?;
    let prefix = clean(dir)?.to_string_lossy().to_string();
    let idx = r.index().map_err(|e| e.to_string())?;
    Ok(idx
        .iter()
        .filter_map(|e| String::from_utf8(e.path).ok())
        .filter(|p| prefix.is_empty() || p.starts_with(&format!("{prefix}/")))
        .take(200)
        .collect::<Vec<_>>()
        .join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Mutex;

    struct Script(Mutex<Vec<Turn>>, Mutex<Vec<Vec<Msg>>>);

    impl ToolLlm for Script {
        async fn turn(&self, _: &str, h: &[Msg], _: &[ToolSpec]) -> Result<Turn, AiError> {
            self.1.lock().expect("l").push(h.to_vec());
            let mut q = self.0.lock().expect("l");
            Ok(if q.is_empty() {
                Turn::Answer("done".into())
            } else {
                q.remove(0)
            })
        }
    }

    fn repo() -> (tempfile::TempDir, git2::Repository) {
        let d = tempfile::tempdir().expect("dir");
        let r = git2::Repository::init(d.path()).expect("init");
        std::fs::write(d.path().join("a.txt"), "one\ntwo\ntoken=abcdef123456\n").expect("w");
        let mut i = r.index().expect("i");
        i.add_path(Path::new("a.txt")).expect("add");
        i.write().expect("write");
        (d, r)
    }

    #[test]
    fn tools_read_the_repository_redact_and_stay_inside_it() {
        let (d, _r) = repo();
        let diff = execute(d.path(), "staged_diff", &json!({"path": "a.txt"}));
        assert!(
            diff.contains("+one") && !diff.contains("abcdef123456"),
            "{diff}"
        );
        assert!(
            execute(
                d.path(),
                "read_file",
                &json!({"path": "a.txt", "start": 2, "end": 2})
            )
            .contains("two")
        );
        assert!(execute(d.path(), "list_files", &json!({})).contains("a.txt"));
        assert!(execute(d.path(), "read_file", &json!({"path": "../x"})).starts_with("error"));
        assert!(
            execute(d.path(), "read_file", &json!({"path": "/etc/passwd"})).starts_with("error")
        );
        assert!(execute(d.path(), "rm", &json!({})).starts_with("error"));
    }

    #[test]
    fn the_loop_runs_the_tools_the_model_asks_for_then_returns_its_answer() {
        let (d, _r) = repo();
        let call = ToolCall {
            id: "1".into(),
            name: "list_files".into(),
            args: json!({}),
        };
        let llm = Script(
            Mutex::new(vec![
                Turn::Calls(String::new(), vec![call]),
                Turn::Answer("ok".into()),
            ]),
            Mutex::default(),
        );
        let got = futures::executor::block_on(run(&llm, d.path(), "s", "task", &|_| {}));
        assert_eq!(got.expect("answer"), "ok");
        let last = llm.1.lock().expect("l").last().cloned().expect("history");
        assert!(
            matches!(&last[2], Msg::Result(_, n, t) if n == "list_files" && t.contains("a.txt"))
        );
    }

    #[test]
    fn a_model_that_only_calls_tools_is_cut_off_and_asked_for_an_answer() {
        let (d, _r) = repo();
        let call = ToolCall {
            id: "1".into(),
            name: "list_files".into(),
            args: json!({}),
        };
        let many = (0..MAX_STEPS)
            .map(|_| Turn::Calls(String::new(), vec![call.clone()]))
            .collect();
        let llm = Script(Mutex::new(many), Mutex::default());
        let got = futures::executor::block_on(run(&llm, d.path(), "s", "task", &|_| {}));
        assert_eq!(got.expect("answer"), "done");
    }
}
