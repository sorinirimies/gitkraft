//! Who answers the AI features (commit drafts, PR summaries, CI explanations, routines): GitKraft's
//! own model call, or an agent harness you already use (`pi`, the Copilot CLI) run headless.
//!
//! [`catalog`] lists the choices, marking the ones that are set up: a provider that has a key, a
//! sign-in or a local server that answered, and a harness that is installed.

use crate::agent::{Msg, ToolLlm, ToolSpec, Turn};
use crate::agent_watch::HarnessKind;
use crate::agent_watch::harness::invocation;
use crate::ai::{AiChoice, AiError, Found, Llm, Preset, Remote};

/// One thing that can answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agent {
    /// GitKraft's own call to a provider.
    Provider(Preset),
    /// A harness started as a program.
    Harness(HarnessKind),
}

impl Agent {
    /// Shown in pickers.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Provider(p) => format!("GitKraft · {}", p.label),
            Self::Harness(HarnessKind::Builtin) => "GitKraft · my default model".into(),
            Self::Harness(HarnessKind::Pi) => "pi (agent harness)".into(),
            Self::Harness(HarnessKind::Copilot) => "GitHub Copilot CLI (agent harness)".into(),
            Self::Harness(HarnessKind::Vscode) => "VS Code chat (opens, no answer back)".into(),
            Self::Harness(HarnessKind::Zed) => "Zed (opens, no answer back)".into(),
        }
    }

    /// The harness and model a routine gets for this choice. A provider is the built-in harness
    /// with the model written `<provider id>/<model>`.
    #[must_use]
    pub fn for_routine(&self) -> (HarnessKind, Option<String>) {
        match self {
            Self::Provider(p) => (
                HarnessKind::Builtin,
                Some(if p.model.is_empty() {
                    p.id.to_string()
                } else {
                    format!("{}/{}", p.id, p.model)
                }),
            ),
            Self::Harness(HarnessKind::Pi) => (HarnessKind::Pi, pi_default_model()),
            Self::Harness(h) => (*h, None),
        }
    }
}

impl Agent {
    /// Whether a routine with this `harness` and `model` runs on this choice.
    #[must_use]
    pub fn runs(&self, harness: HarnessKind, model: Option<&str>) -> bool {
        match self {
            Self::Provider(p) => {
                harness == HarnessKind::Builtin
                    && model.is_some_and(|m| m == p.id || m.starts_with(&format!("{}/", p.id)))
            }
            Self::Harness(HarnessKind::Builtin) => {
                harness == HarnessKind::Builtin
                    && !model.is_some_and(|m| {
                        let id = m.split('/').next().unwrap_or_default();
                        Preset::ALL.iter().any(|p| p.id == id)
                    })
            }
            Self::Harness(h) => *h == harness,
        }
    }
}

/// An entry of the list, with whether it is set up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// The choice.
    pub agent: Agent,
    /// A key, a sign-in, a local server that answered, or an installed program.
    pub ready: bool,
}

impl std::fmt::Display for Item {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} {}",
            if self.ready { "\u{2713}" } else { "  " },
            self.agent.label()
        )
    }
}

/// Whether `program` is on the PATH.
#[must_use]
pub fn installed(program: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|d| {
        let p = d.join(program);
        p.is_file() || cfg!(windows) && d.join(format!("{program}.exe")).is_file()
    })
}

fn harness_program(h: HarnessKind) -> Option<&'static str> {
    match h {
        HarnessKind::Builtin => None,
        HarnessKind::Pi => Some("pi"),
        HarnessKind::Copilot => Some("copilot"),
        HarnessKind::Vscode => Some("code"),
        HarnessKind::Zed => Some("zed"),
    }
}

/// The model pi uses when none is named (`provider/model`), from its settings file.
#[must_use]
pub fn pi_default_model() -> Option<String> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    let text = std::fs::read_to_string(std::path::Path::new(&home).join(".pi/agent/settings.json"))
        .ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let model = v.get("defaultModel")?.as_str()?;
    Some(
        match v.get("defaultProvider").and_then(serde_json::Value::as_str) {
            Some(p) => format!("{p}/{model}"),
            None => model.to_string(),
        },
    )
}

/// Every choice. `found` is what [`crate::ai::discover`] found (the providers set up);
/// without it, a provider counts as set up when a key or a sign-in is stored.
/// `headless_only` drops the editors, which open a window and give nothing back.
#[must_use]
pub fn catalog(found: Option<&[Found]>, headless_only: bool) -> Vec<Item> {
    let env = |n: &str| std::env::var(n).ok();
    let keyring = gitkraft_platforms::credentials::SystemKeyring;
    let mut out: Vec<Item> = Preset::ALL
        .iter()
        .map(|p| {
            let ready = match found {
                Some(f) => f.iter().any(|x| Preset::of_url(&x.base_url) == Some(*p)),
                None => {
                    !p.is_local()
                        && crate::ai::AiConfig {
                            provider: p.provider,
                            model: String::new(),
                            base_url: p.base_url.into(),
                        }
                        .key(&env, &keyring)
                        .is_ok_and(|k| k.is_some())
                }
            };
            Item {
                agent: Agent::Provider(*p),
                ready,
            }
        })
        .collect();
    for h in HarnessKind::ALL {
        if headless_only && !h.headless() {
            continue;
        }
        let ready = harness_program(h).is_none_or(installed);
        out.push(Item {
            agent: Agent::Harness(h),
            ready,
        });
    }
    out
}

/// A harness run headless as a language model: one prompt in, the text printed out.
#[derive(Debug, Clone)]
pub struct HarnessLlm {
    /// Which harness (headless ones only).
    pub kind: HarnessKind,
    /// Its model; its own default when `None`.
    pub model: Option<String>,
}

impl HarnessLlm {
    fn ask(&self, prompt: &str) -> Result<String, AiError> {
        let scratch = std::env::temp_dir();
        let inv = invocation(self.kind, self.model.as_deref(), prompt, &scratch)
            .filter(|_| self.kind.headless())
            .ok_or_else(|| {
                AiError::Transport(format!("{} cannot answer here", self.kind.name()))
            })?;
        let out = std::process::Command::new(&inv.program)
            .args(&inv.args)
            .current_dir(&scratch)
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| {
                AiError::Transport(format!(
                    "{}: {e} (is it installed and on the PATH?)",
                    inv.program
                ))
            })?;
        let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !out.status.success() || text.is_empty() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(AiError::Transport(format!(
                "{} failed: {}",
                inv.program,
                err.trim().lines().last().unwrap_or("no output")
            )));
        }
        Ok(text)
    }
}

/// Added to what a harness is asked, because it may have tools of its own.
const HARNESS_RULE: &str = "Answer with the requested text only. Do not edit, create or delete any file and do not run commands that change anything.";

/// The model behind the AI features: GitKraft's own call or a harness.
#[derive(Debug)]
pub enum Assistant {
    /// A provider's API.
    Remote(Remote),
    /// A harness.
    Harness(HarnessLlm),
}

impl Llm for Assistant {
    async fn complete(&self, system: &str, user: &str) -> Result<String, AiError> {
        match self {
            Self::Remote(r) => r.complete(system, user).await,
            Self::Harness(h) => {
                let prompt = format!("{system}\n\n{HARNESS_RULE}\n\n{user}");
                let h = h.clone();
                crate::wiki_git::blocking(move || h.ask(&prompt))
                    .await
                    .map_err(|e| AiError::Transport(e.to_string()))?
            }
        }
    }
}

impl ToolLlm for Assistant {
    async fn turn(
        &self,
        system: &str,
        history: &[Msg],
        tools: &[ToolSpec],
    ) -> Result<Turn, AiError> {
        match self {
            Self::Remote(r) => r.turn(system, history, tools).await,
            // A harness has its own tools: it gets the task (which already holds the diff).
            Self::Harness(_) => {
                let task = history
                    .iter()
                    .find_map(|m| {
                        if let Msg::User(t) = m {
                            Some(t.as_str())
                        } else {
                            None
                        }
                    })
                    .unwrap_or_default();
                self.complete(system, task).await.map(Turn::Answer)
            }
        }
    }
}

/// The assistant the user chose, over `client` (for a provider).
///
/// Reads the keyring, which may block: call it off the UI thread.
///
/// # Errors
/// No key for a provider that needs one.
pub fn assistant_from_env(client: gitkraft_platforms::DynClient) -> Result<Assistant, AiError> {
    let choice = AiChoice::load();
    if let Some(h) = choice.harness.as_deref().and_then(HarnessKind::parse)
        && h != HarnessKind::Builtin
        && h.headless()
    {
        return Ok(Assistant::Harness(HarnessLlm {
            kind: h,
            model: choice
                .harness_model
                .clone()
                .filter(|m| !m.trim().is_empty()),
        }));
    }
    crate::ai::remote_from_env(client).map(Assistant::Remote)
}

/// [`assistant_from_env`] over the real network.
///
/// # Errors
/// No HTTP client, or no key for a provider that needs one.
pub fn assistant_default() -> Result<Assistant, AiError> {
    let http =
        gitkraft_platforms::ReqwestClient::new().map_err(|e| AiError::Transport(e.to_string()))?;
    assistant_from_env(gitkraft_platforms::DynClient::new(http))
}

/// The provider a routine's model names (`<provider id>/<model>`), as a [`Remote`]; the user's
/// default provider when `spec` is empty or names none.
///
/// # Errors
/// No HTTP client, or no key.
pub fn remote_for(spec: Option<&str>) -> Result<Remote, AiError> {
    let http =
        gitkraft_platforms::ReqwestClient::new().map_err(|e| AiError::Transport(e.to_string()))?;
    let client = gitkraft_platforms::DynClient::new(http);
    let named = spec.and_then(|s| {
        let (id, model) = s.split_once('/').unwrap_or((s, ""));
        Preset::ALL.iter().find(|p| p.id == id).map(|p| {
            let mut c = p.choice();
            if !model.trim().is_empty() {
                c.model = Some(model.trim().to_string());
            }
            c
        })
    });
    match named {
        Some(c) => crate::ai::remote_from_choice(client, &c),
        None => crate::ai::remote_from_env(client),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_provider_becomes_the_builtin_harness_with_a_prefixed_model() {
        let groq = Preset::parse("groq").expect("preset");
        let (h, m) = Agent::Provider(groq).for_routine();
        assert_eq!(h, HarnessKind::Builtin);
        assert_eq!(m.as_deref(), Some("groq/llama-3.3-70b-versatile"));
        assert_eq!(
            Agent::Harness(HarnessKind::Copilot).for_routine(),
            (HarnessKind::Copilot, None)
        );
    }

    #[test]
    fn a_routine_is_matched_to_its_entry() {
        let groq = Agent::Provider(Preset::parse("groq").expect("preset"));
        assert!(groq.runs(HarnessKind::Builtin, Some("groq/llama")));
        assert!(!groq.runs(HarnessKind::Pi, Some("groq/llama")));
        assert!(Agent::Harness(HarnessKind::Builtin).runs(HarnessKind::Builtin, None));
        assert!(!Agent::Harness(HarnessKind::Builtin).runs(HarnessKind::Builtin, Some("groq/x")));
        assert!(Agent::Harness(HarnessKind::Pi).runs(HarnessKind::Pi, Some("a/b")));
    }

    #[test]
    fn the_catalog_lists_every_provider_and_harness_and_drops_editors_when_asked() {
        let all = catalog(Some(&[]), false);
        assert_eq!(all.len(), Preset::ALL.len() + HarnessKind::ALL.len());
        assert!(
            all.iter()
                .all(|i| !matches!(i.agent, Agent::Provider(_)) || !i.ready)
        );
        let headless = catalog(Some(&[]), true);
        assert_eq!(headless.len(), Preset::ALL.len() + 3);
    }

    #[test]
    fn an_editor_harness_cannot_answer() {
        let h = HarnessLlm {
            kind: HarnessKind::Zed,
            model: None,
        };
        assert!(h.ask("hi").is_err());
    }
}
