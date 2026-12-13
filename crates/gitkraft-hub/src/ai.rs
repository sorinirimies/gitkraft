//! AI helpers that only ever *draft*: explain why a CI job failed. Nothing here changes a forge.
//!
//! The model sits behind [`Llm`], so tests run without a network and a front-end can swap the
//! provider. What is sent is redacted first ([`redact`]) and trimmed to the part that matters
//! ([`focus`]). The API key never goes in a config file: environment, then the system keyring.

use gitkraft_platforms::credentials::SecretStore;
use gitkraft_platforms::http::{HttpClient, Method, Request};
use gitkraft_platforms::{DynClient, Secret};
use serde_json::{Value, json};

/// Characters of log a prompt may carry.
pub const MAX_LOG_CHARS: usize = 12_000;

/// Why an AI call did not give an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiError {
    /// No key found; the text says where to put one.
    NoKey(String),
    /// The provider said no (status and message).
    Provider(u16, String),
    /// The network failed or the answer was not what the API documents.
    Transport(String),
}

impl std::fmt::Display for AiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoKey(m) | Self::Transport(m) => f.write_str(m),
            Self::Provider(s, m) => write!(f, "the AI provider answered {s}: {m}"),
        }
    }
}

impl std::error::Error for AiError {}

/// A language model that completes one prompt.
pub trait Llm: Send + Sync {
    /// Answers `user` under the instructions in `system`.
    fn complete(
        &self,
        system: &str,
        user: &str,
    ) -> impl std::future::Future<Output = Result<String, AiError>> + Send;
}

/// Which API dialect to speak.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    /// Anthropic's Messages API.
    Anthropic,
    /// OpenAI's chat completions, which OpenAI-compatible servers (Ollama, LM Studio, vLLM) speak too.
    OpenAi,
}

impl Provider {
    /// `anthropic` or `openai`.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "anthropic" | "claude" => Some(Self::Anthropic),
            "openai" | "openai-compatible" | "local" | "ollama" => Some(Self::OpenAi),
            _ => None,
        }
    }

    /// The name used in the keyring and in messages.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
            Self::OpenAi => "openai",
        }
    }

    fn keyring_host(self) -> String {
        format!("ai.{}", self.name())
    }

    fn env_names(self) -> [&'static str; 2] {
        match self {
            Self::Anthropic => ["GITKRAFT_AI_KEY", "ANTHROPIC_API_KEY"],
            Self::OpenAi => ["GITKRAFT_AI_KEY", "OPENAI_API_KEY"],
        }
    }
}

/// A ready-made endpoint: who it is, which dialect it speaks, where the key comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preset {
    /// Short name; also the keyring entry (`ai.<id>`) and what `ai-key` takes.
    pub id: &'static str,
    /// Shown in pickers.
    pub label: &'static str,
    /// The API dialect.
    pub provider: Provider,
    /// Endpoint without a trailing slash.
    pub base_url: &'static str,
    /// Model used until another is picked.
    pub model: &'static str,
    /// Environment variable that may hold the key; empty for a local server.
    pub key_env: &'static str,
    /// Page where the key is made; empty for a local server.
    pub key_url: &'static str,
}

impl Preset {
    /// Every endpoint offered. Local servers need no key.
    pub const ALL: [Self; 12] = [
        Self {
            id: "anthropic",
            label: "Anthropic",
            provider: Provider::Anthropic,
            base_url: "https://api.anthropic.com",
            model: "claude-sonnet-4-5",
            key_env: "ANTHROPIC_API_KEY",
            key_url: "https://console.anthropic.com/settings/keys",
        },
        Self {
            id: "openai",
            label: "OpenAI",
            provider: Provider::OpenAi,
            base_url: "https://api.openai.com/v1",
            model: "gpt-4o-mini",
            key_env: "OPENAI_API_KEY",
            key_url: "https://platform.openai.com/api-keys",
        },
        Self {
            id: "openrouter",
            label: "OpenRouter",
            provider: Provider::OpenAi,
            base_url: "https://openrouter.ai/api/v1",
            model: "anthropic/claude-sonnet-4.5",
            key_env: "OPENROUTER_API_KEY",
            key_url: "https://openrouter.ai/keys",
        },
        Self {
            id: "groq",
            label: "Groq",
            provider: Provider::OpenAi,
            base_url: "https://api.groq.com/openai/v1",
            model: "llama-3.3-70b-versatile",
            key_env: "GROQ_API_KEY",
            key_url: "https://console.groq.com/keys",
        },
        Self {
            id: "mistral",
            label: "Mistral",
            provider: Provider::OpenAi,
            base_url: "https://api.mistral.ai/v1",
            model: "mistral-large-latest",
            key_env: "MISTRAL_API_KEY",
            key_url: "https://console.mistral.ai/api-keys",
        },
        Self {
            id: "deepseek",
            label: "DeepSeek",
            provider: Provider::OpenAi,
            base_url: "https://api.deepseek.com/v1",
            model: "deepseek-chat",
            key_env: "DEEPSEEK_API_KEY",
            key_url: "https://platform.deepseek.com/api_keys",
        },
        Self {
            id: "gemini",
            label: "Google Gemini",
            provider: Provider::OpenAi,
            base_url: "https://generativelanguage.googleapis.com/v1beta/openai",
            model: "gemini-2.5-flash",
            key_env: "GEMINI_API_KEY",
            key_url: "https://aistudio.google.com/apikey",
        },
        Self {
            id: "github",
            label: "GitHub Models",
            provider: Provider::OpenAi,
            base_url: "https://models.github.ai/inference",
            model: "openai/gpt-4o-mini",
            key_env: "GITHUB_TOKEN",
            key_url: "https://github.com/settings/personal-access-tokens/new",
        },
        Self {
            id: "copilot",
            label: "GitHub Copilot (sign in)",
            provider: Provider::OpenAi,
            base_url: "https://api.individual.githubcopilot.com",
            model: "gpt-4o",
            key_env: "",
            key_url: "https://github.com/login/device",
        },
        Self {
            id: "ollama",
            label: "Ollama (this machine)",
            provider: Provider::OpenAi,
            base_url: "http://localhost:11434/v1",
            model: "llama3.2",
            key_env: "",
            key_url: "",
        },
        Self {
            id: "lmstudio",
            label: "LM Studio (this machine)",
            provider: Provider::OpenAi,
            base_url: "http://localhost:1234/v1",
            model: "",
            key_env: "",
            key_url: "",
        },
        Self {
            id: "vllm",
            label: "vLLM / llama.cpp (this machine)",
            provider: Provider::OpenAi,
            base_url: "http://localhost:8000/v1",
            model: "",
            key_env: "",
            key_url: "",
        },
    ];

    /// The preset with this id (or a dialect name: `claude`, `local`...).
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().to_ascii_lowercase();
        Self::ALL.iter().copied().find(|p| p.id == s).or_else(|| {
            Provider::parse(&s).and_then(|d| Self::ALL.iter().copied().find(|p| p.provider == d))
        })
    }

    /// The preset serving `base_url`.
    #[must_use]
    pub fn of_url(base_url: &str) -> Option<Self> {
        let u = base_url.trim_end_matches('/');
        if crate::copilot::is_copilot_url(u) {
            return Self::parse("copilot");
        }
        Self::ALL.iter().copied().find(|p| p.base_url == u)
    }

    /// Whether you sign in on the web instead of pasting a key (the secret kept is a login token).
    #[must_use]
    pub fn is_login(&self) -> bool {
        self.id == "copilot"
    }

    /// Whether it runs on this machine and needs no key.
    #[must_use]
    pub fn is_local(&self) -> bool {
        self.key_url.is_empty()
    }

    /// Whether a key is made on a web page (not a local server, not a sign-in).
    #[must_use]
    pub fn needs_key_page(&self) -> bool {
        !self.is_local() && !self.is_login()
    }

    fn keyring_host(&self) -> String {
        format!("ai.{}", self.id)
    }

    /// Stores `key` in the keyring for this endpoint.
    ///
    /// # Errors
    /// The keyring refuses.
    pub fn save_key(&self, key: &str) -> Result<(), String> {
        use gitkraft_platforms::credentials::SecretStore;
        gitkraft_platforms::credentials::SystemKeyring
            .set(&self.keyring_host(), &Secret::new(key.trim()))
    }

    #[cfg(test)]
    fn save_key_with(&self, store: &impl SecretStore, key: &str) {
        store
            .set(&self.keyring_host(), &Secret::new(key.trim()))
            .expect("set");
    }

    /// The `choice` this preset stands for.
    #[must_use]
    pub fn choice(&self) -> AiChoice {
        AiChoice {
            provider: Some(self.provider.name().to_string()),
            model: (!self.model.is_empty()).then(|| self.model.to_string()),
            base_url: Some(self.base_url.to_string()),
            defaults: std::collections::BTreeMap::new(),
            harness: None,
            harness_model: None,
        }
    }
}

impl std::fmt::Display for Preset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label)
    }
}

/// The model picked in a front-end, kept in `ai-model.toml` in the config folder. What is set
/// here wins over `GITKRAFT_AI_*`, so a GUI started from a launcher (no shell environment) still
/// uses it.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AiChoice {
    /// `anthropic` or `openai` (also Ollama, LM Studio, vLLM through `base_url`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// Model name; empty: the provider's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Endpoint, for a local server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// The default model of each provider (by preset id), restored when it is picked again.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub defaults: std::collections::BTreeMap<String, String>,
    /// An agent harness answers instead of a provider (`pi`, `copilot`); none: the provider does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
    /// The harness's model; its own default when empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness_model: Option<String>,
}

impl AiChoice {
    /// Makes a harness the one that answers.
    pub fn pick_harness(&mut self, harness: &str, model: Option<String>) {
        self.harness = Some(harness.to_string());
        self.harness_model = model.filter(|m| !m.trim().is_empty());
    }

    /// Makes `preset` the provider, with the model last chosen for it (else its own default).
    pub fn pick_preset(&mut self, preset: &Preset) {
        let defaults = std::mem::take(&mut self.defaults);
        *self = preset.choice();
        if let Some(m) = defaults.get(preset.id) {
            self.model = Some(m.clone());
        }
        self.defaults = defaults;
    }

    /// Sets the model and remembers it as the default of `preset`.
    pub fn set_model(&mut self, preset: &Preset, model: &str) {
        let m = model.trim();
        if m.is_empty() {
            self.model = None;
            self.defaults.remove(preset.id);
        } else {
            self.model = Some(m.to_string());
            self.defaults.insert(preset.id.to_string(), m.to_string());
        }
    }

    fn path() -> Option<std::path::PathBuf> {
        crate::commit_ai::global_dir().map(|d| d.join("ai-model.toml"))
    }

    /// The saved choice; nothing set when there is no file or it is broken.
    #[must_use]
    pub fn load() -> Self {
        Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// Saves the choice.
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn save(&self) -> Result<(), String> {
        let p = Self::path().ok_or("no config directory")?;
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(p, toml::to_string_pretty(self).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())
    }

    /// `base` with what is set here laid over it. A new provider brings its own default model and
    /// endpoint unless these are set too.
    #[must_use]
    pub fn apply(&self, base: AiConfig) -> AiConfig {
        let mut c = base;
        if let Some(p) = self.provider.as_deref().and_then(Provider::parse)
            && p != c.provider
        {
            c = AiConfig::from_env(&|n: &str| match n {
                "GITKRAFT_AI_PROVIDER" => Some(p.name().to_string()),
                _ => None,
            });
        }
        if let Some(m) = self
            .model
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
        {
            c.model = m.to_string();
        }
        if let Some(u) = self
            .base_url
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())
        {
            c.base_url = u.trim_end_matches('/').to_string();
        }
        c
    }
}

impl Provider {
    /// Both providers.
    pub const ALL: [Self; 2] = [Self::Anthropic, Self::OpenAi];

    /// Models worth offering; any other name can be typed.
    #[must_use]
    pub fn models(self) -> &'static [&'static str] {
        match self {
            Self::Anthropic => &["claude-sonnet-4-5", "claude-haiku-4-5", "claude-opus-4-1"],
            Self::OpenAi => &["gpt-4o-mini", "gpt-4o", "gpt-4.1", "gpt-4.1-mini"],
        }
    }

    /// Stores `key` in the keyring for this provider.
    ///
    /// # Errors
    /// The keyring refuses.
    pub fn save_key(self, key: &str) -> Result<(), String> {
        use gitkraft_platforms::credentials::SecretStore;
        gitkraft_platforms::credentials::SystemKeyring
            .set(&self.keyring_host(), &Secret::new(key.trim()))
    }
}

impl std::fmt::Display for Provider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Anthropic => "Anthropic",
            Self::OpenAi => "OpenAI / local",
        })
    }
}

/// Provider, model and endpoint; no secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiConfig {
    /// The API dialect.
    pub provider: Provider,
    /// Model name.
    pub model: String,
    /// Base URL without a trailing slash.
    pub base_url: String,
}

impl AiConfig {
    /// Reads `GITKRAFT_AI_PROVIDER`, `GITKRAFT_AI_MODEL` and `GITKRAFT_AI_BASE_URL`; with none set,
    /// Anthropic is used when `ANTHROPIC_API_KEY` exists, else OpenAI.
    pub fn from_env(env: &impl Fn(&str) -> Option<String>) -> Self {
        let provider = env("GITKRAFT_AI_PROVIDER")
            .and_then(|p| Provider::parse(&p))
            .unwrap_or_else(|| {
                if env("ANTHROPIC_API_KEY").is_some() || env("OPENAI_API_KEY").is_none() {
                    Provider::Anthropic
                } else {
                    Provider::OpenAi
                }
            });
        let model = env("GITKRAFT_AI_MODEL").unwrap_or_else(|| {
            match provider {
                Provider::Anthropic => "claude-sonnet-4-5",
                Provider::OpenAi => "gpt-4o-mini",
            }
            .to_string()
        });
        let base_url = env("GITKRAFT_AI_BASE_URL").unwrap_or_else(|| {
            match provider {
                Provider::Anthropic => "https://api.anthropic.com",
                Provider::OpenAi => "https://api.openai.com/v1",
            }
            .to_string()
        });
        Self {
            provider,
            model,
            base_url: base_url.trim_end_matches('/').to_string(),
        }
    }

    /// Whether the endpoint is on this machine, where a key is optional.
    #[must_use]
    pub fn is_local(&self) -> bool {
        let rest = self.base_url.split("://").nth(1).unwrap_or(&self.base_url);
        ["localhost", "127.0.0.1", "[::1]"]
            .iter()
            .any(|h| rest.starts_with(h))
    }

    /// The key: environment, then keyring. A local endpoint may go without.
    ///
    /// # Errors
    /// [`AiError::NoKey`] with the ways to provide one.
    pub fn key(
        &self,
        env: &impl Fn(&str) -> Option<String>,
        store: &impl SecretStore,
    ) -> Result<Option<Secret>, AiError> {
        let preset = Preset::of_url(&self.base_url);
        let mut names = vec!["GITKRAFT_AI_KEY"];
        match preset {
            Some(p) if !p.key_env.is_empty() => names.push(p.key_env),
            Some(_) => {}
            None => names.push(self.provider.env_names()[1]),
        }
        let from_env = names
            .iter()
            .find_map(|n| env(n).filter(|v| !v.trim().is_empty()));
        if let Some(k) = from_env {
            return Ok(Some(Secret::new(k.trim())));
        }
        let host = preset.map_or_else(|| self.provider.keyring_host(), |p| p.keyring_host());
        if let Some(k) = store.get(&host) {
            return Ok(Some(k));
        }
        if self.is_local() {
            return Ok(None);
        }
        Err(AiError::NoKey(format!(
            "no API key for {}: set {} or run `gitkraft-tui ai-key {}`",
            preset.map_or(self.provider.name(), |p| p.id),
            preset
                .filter(|p| !p.key_env.is_empty())
                .map_or(self.provider.env_names()[1], |p| p.key_env),
            preset.map_or(self.provider.name(), |p| p.id)
        )))
    }
}

/// The real model over HTTP.
#[derive(Debug)]
pub struct Remote {
    client: DynClient,
    config: AiConfig,
    key: Option<Secret>,
}

impl Remote {
    /// A model reached through `client`.
    #[must_use]
    pub fn new(client: DynClient, config: AiConfig, key: Option<Secret>) -> Self {
        Self {
            client,
            config,
            key,
        }
    }

    fn request(&self, system: &str, user: &str) -> Request {
        let (url, body, mut headers) = match self.config.provider {
            Provider::Anthropic => (
                format!("{}/v1/messages", self.config.base_url),
                json!({
                    "model": self.config.model,
                    "max_tokens": 1500,
                    "system": system,
                    "messages": [{"role": "user", "content": user}],
                }),
                vec![("anthropic-version".to_string(), "2023-06-01".to_string())],
            ),
            Provider::OpenAi => (
                format!("{}/chat/completions", self.config.base_url),
                json!({
                    "model": self.config.model,
                    "messages": [
                        {"role": "system", "content": system},
                        {"role": "user", "content": user},
                    ],
                }),
                Vec::new(),
            ),
        };
        if let Some(k) = &self.key {
            headers.push(match self.config.provider {
                Provider::Anthropic => ("x-api-key".into(), k.expose().into()),
                Provider::OpenAi => ("authorization".into(), format!("Bearer {}", k.expose())),
            });
        }
        headers.push(("content-type".into(), "application/json".into()));
        if crate::copilot::is_copilot_url(&url) {
            headers.extend(crate::copilot::HEADERS.map(|(k, v)| (k.into(), v.into())));
        }
        Request {
            method: Method::Post,
            url,
            headers,
            body: Some(body.to_string().into_bytes()),
        }
    }
}

impl Remote {
    fn agent_request(
        &self,
        system: &str,
        history: &[crate::agent::Msg],
        tools: &[crate::agent::ToolSpec],
    ) -> Request {
        use crate::agent::Msg;
        let schema = |t: &crate::agent::ToolSpec| -> Value {
            serde_json::from_str(t.schema).unwrap_or_else(|_| json!({"type": "object"}))
        };
        let (url, body, mut headers) = match self.config.provider {
            Provider::Anthropic => {
                let mut messages: Vec<Value> = Vec::new();
                for m in history {
                    match m {
                        Msg::User(t) => messages.push(json!({"role": "user", "content": t})),
                        Msg::Assistant(t, calls) => {
                            let mut blocks = Vec::new();
                            if !t.trim().is_empty() {
                                blocks.push(json!({"type": "text", "text": t}));
                            }
                            for c in calls {
                                blocks.push(json!({"type": "tool_use", "id": c.id, "name": c.name, "input": c.args}));
                            }
                            messages.push(json!({"role": "assistant", "content": blocks}));
                        }
                        Msg::Result(id, _, text) => {
                            let block =
                                json!({"type": "tool_result", "tool_use_id": id, "content": text});
                            // Results of one turn share one user message.
                            match messages.last_mut() {
                                Some(l) if l["role"] == "user" && l["content"].is_array() => {
                                    if let Some(a) = l["content"].as_array_mut() {
                                        a.push(block);
                                    }
                                }
                                _ => messages.push(json!({"role": "user", "content": [block]})),
                            }
                        }
                    }
                }
                let mut b = json!({"model": self.config.model, "max_tokens": 2000, "system": system, "messages": messages});
                if !tools.is_empty() {
                    b["tools"] = tools
                        .iter()
                        .map(|t| json!({"name": t.name, "description": t.about, "input_schema": schema(t)}))
                        .collect();
                }
                (
                    format!("{}/v1/messages", self.config.base_url),
                    b,
                    vec![("anthropic-version".to_string(), "2023-06-01".to_string())],
                )
            }
            Provider::OpenAi => {
                let mut messages = vec![json!({"role": "system", "content": system})];
                for m in history {
                    match m {
                        Msg::User(t) => messages.push(json!({"role": "user", "content": t})),
                        Msg::Assistant(t, calls) => {
                            let mut a = json!({"role": "assistant", "content": t});
                            if !calls.is_empty() {
                                a["tool_calls"] = calls
                                    .iter()
                                    .map(|c| json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": c.args.to_string()}}))
                                    .collect();
                            }
                            messages.push(a);
                        }
                        Msg::Result(id, _, text) => {
                            messages
                                .push(json!({"role": "tool", "tool_call_id": id, "content": text}));
                        }
                    }
                }
                let mut b = json!({"model": self.config.model, "messages": messages});
                if !tools.is_empty() {
                    b["tools"] = tools
                        .iter()
                        .map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.about, "parameters": schema(t)}}))
                        .collect();
                }
                (
                    format!("{}/chat/completions", self.config.base_url),
                    b,
                    Vec::new(),
                )
            }
        };
        if let Some(k) = &self.key {
            headers.push(match self.config.provider {
                Provider::Anthropic => ("x-api-key".into(), k.expose().into()),
                Provider::OpenAi => ("authorization".into(), format!("Bearer {}", k.expose())),
            });
        }
        headers.push(("content-type".into(), "application/json".into()));
        if crate::copilot::is_copilot_url(&url) {
            headers.extend(crate::copilot::HEADERS.map(|(k, v)| (k.into(), v.into())));
        }
        Request {
            method: Method::Post,
            url,
            headers,
            body: Some(body.to_string().into_bytes()),
        }
    }
}

/// What a tool-calling answer holds in either dialect.
fn turn_of(provider: Provider, v: &Value) -> Option<crate::agent::Turn> {
    use crate::agent::{ToolCall, Turn};
    let (text, calls): (String, Vec<ToolCall>) = match provider {
        Provider::Anthropic => {
            let blocks = v["content"].as_array()?;
            let text = blocks
                .iter()
                .filter_map(|b| b["text"].as_str())
                .collect::<Vec<_>>()
                .join("");
            let calls = blocks
                .iter()
                .filter(|b| b["type"] == "tool_use")
                .map(|b| ToolCall {
                    id: b["id"].as_str().unwrap_or_default().to_string(),
                    name: b["name"].as_str().unwrap_or_default().to_string(),
                    args: b["input"].clone(),
                })
                .collect();
            (text, calls)
        }
        Provider::OpenAi => {
            let m = &v["choices"][0]["message"];
            let calls = m["tool_calls"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|c| ToolCall {
                            id: c["id"].as_str().unwrap_or_default().to_string(),
                            name: c["function"]["name"]
                                .as_str()
                                .unwrap_or_default()
                                .to_string(),
                            args: c["function"]["arguments"]
                                .as_str()
                                .and_then(|s| serde_json::from_str(s).ok())
                                .unwrap_or(Value::Null),
                        })
                        .collect()
                })
                .unwrap_or_default();
            (m["content"].as_str().unwrap_or_default().to_string(), calls)
        }
    };
    let calls: Vec<ToolCall> = calls;
    if calls.is_empty() {
        let t = text.trim().to_string();
        (!t.is_empty()).then_some(Turn::Answer(t))
    } else {
        Some(Turn::Calls(text, calls))
    }
}

impl crate::agent::ToolLlm for Remote {
    async fn turn(
        &self,
        system: &str,
        history: &[crate::agent::Msg],
        tools: &[crate::agent::ToolSpec],
    ) -> Result<crate::agent::Turn, AiError> {
        let res = self
            .client
            .send(self.agent_request(system, history, tools))
            .await
            .map_err(|e| AiError::Transport(e.to_string()))?;
        let v: Value = serde_json::from_slice(&res.body).unwrap_or(Value::Null);
        if !(200..300).contains(&res.status) {
            let msg = v["error"]["message"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| res.text().chars().take(200).collect());
            return Err(AiError::Provider(res.status, msg));
        }
        turn_of(self.config.provider, &v)
            .ok_or_else(|| AiError::Transport("the AI answer had no text".into()))
    }
}

/// The text of an answer in either dialect.
fn answer_of(provider: Provider, v: &Value) -> Option<String> {
    let text = match provider {
        Provider::Anthropic => v["content"]
            .as_array()?
            .iter()
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join(""),
        Provider::OpenAi => v["choices"][0]["message"]["content"].as_str()?.to_string(),
    };
    let text = text.trim().to_string();
    (!text.is_empty()).then_some(text)
}

impl Llm for Remote {
    async fn complete(&self, system: &str, user: &str) -> Result<String, AiError> {
        let res = self
            .client
            .send(self.request(system, user))
            .await
            .map_err(|e| AiError::Transport(e.to_string()))?;
        let v: Value = serde_json::from_slice(&res.body).unwrap_or(Value::Null);
        if !(200..300).contains(&res.status) {
            let msg = v["error"]["message"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| res.text().chars().take(200).collect());
            return Err(AiError::Provider(res.status, msg));
        }
        answer_of(self.config.provider, &v)
            .ok_or_else(|| AiError::Transport("the AI answer had no text".into()))
    }
}

const SECRET_PREFIXES: [&str; 12] = [
    "ghp_",
    "gho_",
    "ghs_",
    "ghu_",
    "ghr_",
    "github_pat_",
    "glpat-",
    "sk-",
    "xoxb-",
    "xoxp-",
    "npm_",
    "AKIA",
];
const SECRET_WORDS: [&str; 6] = ["token", "secret", "password", "passwd", "api_key", "apikey"];
const MASK: &str = "[redacted]";

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+' | '/')
}

fn looks_secret(word: &str) -> bool {
    if SECRET_PREFIXES.iter().any(|p| word.starts_with(p)) && word.len() >= 12 {
        return true;
    }
    // A JWT: three dot-separated base64 parts starting with `eyJ`.
    word.starts_with("eyJ") && word.matches('.').count() == 2 && word.len() > 40
}

fn redact_line(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    // `Authorization: Bearer x` and `token=x` / `password: x`.
    if let Some(i) = lower.find("bearer ") {
        return format!("{}{MASK}", &line[..i + 7]);
    }
    for w in SECRET_WORDS {
        let mut from = 0;
        while let Some(p) = lower[from..].find(w) {
            let after = from + p + w.len();
            let rest = &line[after..];
            let trimmed = rest.trim_start_matches(['"', '\'', ' ']);
            if let Some(value) = trimmed.strip_prefix(['=', ':']) {
                let value = value.trim_start_matches(['"', '\'', ' ']);
                if !value.is_empty() && !value.starts_with('$') && !value.starts_with("${{") {
                    let cut = line.len() - value.len();
                    return format!("{}{MASK}", &line[..cut]);
                }
            }
            from = after;
        }
    }
    let mut out = String::with_capacity(line.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if looks_secret(word) {
            out.push_str(MASK);
        } else {
            out.push_str(word);
        }
        word.clear();
    };
    for c in line.chars() {
        if is_word_char(c) {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// Masks what looks like a credential: well-known token prefixes, JWTs, bearer headers and
/// `password=…`-style values (not `$VARIABLE` references).
#[must_use]
pub fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        out.push_str(&redact_line(line));
        out.push('\n');
    }
    out
}

fn is_error_line(line: &str) -> bool {
    let l = line.to_ascii_lowercase();
    [
        "error",
        "fail",
        "panicked",
        "fatal",
        "exception",
        "denied",
        "✗",
    ]
    .iter()
    .any(|w| l.contains(w))
}

/// Cuts `log` to at most `max` characters: the tail (where builds fail) plus a few lines of
/// context before the first error line when it lies earlier.
#[must_use]
pub fn focus(log: &str, max: usize) -> String {
    let lines: Vec<&str> = log.lines().collect();
    let total: usize = lines.iter().map(|l| l.chars().count() + 1).sum();
    if total <= max {
        return lines.join("\n");
    }
    let tail_budget = max * 3 / 4;
    let mut start = lines.len();
    let mut used = 0;
    while start > 0 {
        let n = lines[start - 1].chars().count() + 1;
        if used + n > tail_budget {
            break;
        }
        used += n;
        start -= 1;
    }
    let mut out = String::new();
    if let Some(first) = lines
        .iter()
        .position(|l| is_error_line(l))
        .filter(|i| *i < start)
    {
        let from = first.saturating_sub(3);
        let mut head_used = 0;
        for l in &lines[from..(first + 4).min(start)] {
            head_used += l.chars().count() + 1;
            if head_used > max - tail_budget {
                break;
            }
            out.push_str(l);
            out.push('\n');
        }
        out.push_str("[... log cut ...]\n");
    } else if start > 0 {
        out.push_str("[... earlier lines cut ...]\n");
    }
    out.push_str(&lines[start..].join("\n"));
    out
}

/// What the model is told about a failed job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailureContext {
    /// `host/owner/name`.
    pub repo: String,
    /// Workflow or pipeline name.
    pub workflow: String,
    /// Job name.
    pub job: String,
    /// Branch it ran on.
    pub branch: String,
    /// The raw job log.
    pub log: String,
}

const EXPLAIN_SYSTEM: &str = "You explain why a CI job failed, for the developer who owns the repository. \
Answer in short plain text with three parts: Cause (one or two sentences, name the failing step and the \
exact error), Fix (concrete changes or commands), and Flaky? (yes only when the log points to \
infrastructure or timing rather than the code). Quote log lines sparingly. Never invent files or output \
that the log does not show; if the log does not say, say so. Secrets in the log are masked: do not ask for them.";

/// The redacted, focused prompt that [`explain_failure`] sends; shown by `--dry-run` so nobody has
/// to take the redaction on trust.
#[must_use]
pub fn failure_prompt(ctx: &FailureContext) -> String {
    format!(
        "Repository: {}\nWorkflow: {}\nJob: {}\nBranch: {}\n\nLog:\n{}",
        ctx.repo,
        ctx.workflow,
        ctx.job,
        ctx.branch,
        focus(&redact(&ctx.log), MAX_LOG_CHARS)
    )
}

/// Asks `llm` why the job failed.
///
/// # Errors
/// Whatever the model call fails with.
pub async fn explain_failure(llm: &impl Llm, ctx: &FailureContext) -> Result<String, AiError> {
    llm.complete(EXPLAIN_SYSTEM, &failure_prompt(ctx)).await
}

/// The model chosen by the environment (`GITKRAFT_AI_*`) and the keyring, reached through `client`.
///
/// Reads the keyring, which may block: call it off the UI thread.
///
/// # Errors
/// No key for a provider that needs one.
pub fn remote_from_env(client: DynClient) -> Result<Remote, AiError> {
    remote_from_choice(client, &AiChoice::load())
}

/// Like [`remote_from_env`], for this `choice` instead of the saved one.
///
/// # Errors
/// No key for a provider that needs one.
pub fn remote_from_choice(client: DynClient, choice: &AiChoice) -> Result<Remote, AiError> {
    let env = |n: &str| std::env::var(n).ok();
    let mut config = choice.apply(AiConfig::from_env(&env));
    let mut key = config.key(&env, &gitkraft_platforms::credentials::SystemKeyring)?;
    if Preset::of_url(&config.base_url).is_some_and(|p| p.is_login()) {
        // The saved secret is the GitHub sign-in: trade it for a Copilot token now.
        let github = key.take().ok_or_else(|| {
            AiError::NoKey("not signed in: use Sign in with GitHub Copilot".into())
        })?;
        let session =
            futures::executor::block_on(crate::copilot::session(&client, github.expose()))
                .map_err(AiError::Transport)?;
        config.base_url = session.base_url;
        key = Some(Secret::new(session.token));
    }
    Ok(Remote::new(client, config, key))
}

/// [`remote_from_env`] over the real network (no cache: a model answer must never be a stale one).
///
/// Reads the keyring, which may block: call it off the UI thread.
///
/// # Errors
/// No HTTP client, or no key for a provider that needs one.
pub fn remote_default() -> Result<Remote, AiError> {
    let http =
        gitkraft_platforms::ReqwestClient::new().map_err(|e| AiError::Transport(e.to_string()))?;
    remote_from_env(DynClient::new(http))
}

/// Where models were found: a provider and endpoint that answered, and what it offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// The API dialect.
    pub provider: Provider,
    /// Endpoint to use.
    pub base_url: String,
    /// Shown to the user: "Anthropic", "Ollama (this machine)"...
    pub label: String,
    /// Model names the endpoint listed.
    pub models: Vec<String>,
}

/// The model names in a list answer (`data[].id`, or Ollama's `models[].name`).
#[must_use]
pub fn models_of(v: &Value) -> Vec<String> {
    let mut out: Vec<String> = v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["id"].as_str())
        .chain(
            v["models"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| m["name"].as_str()),
        )
        .map(str::to_string)
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Asks one endpoint which models it has.
///
/// # Errors
/// The endpoint does not answer or refuses the key.
pub async fn list_models(
    client: &DynClient,
    provider: Provider,
    base_url: &str,
    key: Option<&Secret>,
) -> Result<Vec<String>, AiError> {
    let base = base_url.trim_end_matches('/');
    let (url, mut headers) = match provider {
        Provider::Anthropic => (
            format!("{base}/v1/models?limit=100"),
            vec![("anthropic-version".to_string(), "2023-06-01".to_string())],
        ),
        Provider::OpenAi => (format!("{base}/models"), Vec::new()),
    };
    if let Some(k) = key {
        headers.push(match provider {
            Provider::Anthropic => ("x-api-key".into(), k.expose().into()),
            Provider::OpenAi => ("authorization".into(), format!("Bearer {}", k.expose())),
        });
    }
    if crate::copilot::is_copilot_url(&url) {
        headers.extend(crate::copilot::HEADERS.map(|(k, v)| (k.into(), v.into())));
    }
    let res = client
        .send(Request {
            method: Method::Get,
            url,
            headers,
            body: None,
        })
        .await
        .map_err(|e| AiError::Transport(e.to_string()))?;
    if !(200..300).contains(&res.status) {
        return Err(AiError::Provider(
            res.status,
            res.text().chars().take(120).collect(),
        ));
    }
    let models = models_of(&serde_json::from_slice(&res.body).unwrap_or(Value::Null));
    if models.is_empty() {
        Err(AiError::Transport("no models listed".into()))
    } else {
        Ok(models)
    }
}

/// Looks for what is available: Anthropic and OpenAI when a key is set (environment or keyring),
/// the configured endpoint, and local servers (Ollama, LM Studio) on their usual ports. Whatever
/// does not answer is left out. Reads the keyring: call it off the UI thread.
pub async fn discover(client: DynClient) -> Vec<Found> {
    let env = |n: &str| std::env::var(n).ok();
    let configured = AiChoice::load().apply(AiConfig::from_env(&env));
    let keyring = gitkraft_platforms::credentials::SystemKeyring;
    let mut targets: Vec<(Provider, String, String, Option<Secret>)> = Vec::new();
    for p in Preset::ALL {
        let cfg = AiConfig {
            provider: p.provider,
            model: String::new(),
            base_url: p.base_url.into(),
        };
        // A cloud endpoint is asked only when there is a key; a local one always.
        match cfg.key(&env, &keyring) {
            Ok(Some(github)) if p.is_login() => {
                if let Ok(s) = crate::copilot::session(&client, github.expose()).await {
                    targets.push((
                        p.provider,
                        s.base_url,
                        p.label.into(),
                        Some(Secret::new(s.token)),
                    ));
                }
            }
            Ok(k) if k.is_some() || p.is_local() => {
                targets.push((p.provider, p.base_url.into(), p.label.into(), k));
            }
            _ => {}
        }
    }
    if !targets.iter().any(|t| t.1 == configured.base_url) {
        let key = configured.key(&env, &keyring).ok().flatten();
        targets.push((
            configured.provider,
            configured.base_url.clone(),
            configured.base_url.clone(),
            key,
        ));
    }
    let calls = targets.into_iter().map(|(provider, base_url, label, key)| {
        let client = client.clone();
        async move {
            let models = list_models(&client, provider, &base_url, key.as_ref())
                .await
                .ok()?;
            Some(Found {
                provider,
                base_url,
                label,
                models,
            })
        }
    });
    futures::future::join_all(calls)
        .await
        .into_iter()
        .flatten()
        .collect()
}

/// Reads the log of `job` and gathers what the model is told about its failure.
///
/// # Errors
/// The log cannot be fetched.
pub async fn failure_context<C: gitkraft_platforms::HttpClient + Clone>(
    ci: &gitkraft_ci::CiBackend<C>,
    run: &gitkraft_ci::Run,
    job: &gitkraft_ci::Job,
) -> Result<FailureContext, String> {
    let log = ci
        .job_log(&run.repo, job.id)
        .await
        .map_err(|e| e.to_string())?;
    Ok(FailureContext {
        repo: run.repo.key(),
        workflow: run.name.clone(),
        job: job.name.clone(),
        branch: run.branch.clone(),
        log: gitkraft_ci::log::strip_ansi(&log),
    })
}

/// The job to explain: `wanted` if it failed, otherwise the first failed one.
#[must_use]
pub fn failed_job(jobs: &[gitkraft_ci::Job], wanted: Option<u64>) -> Option<&gitkraft_ci::Job> {
    wanted
        .and_then(|id| jobs.iter().find(|j| j.id == id))
        .filter(|j| j.status == gitkraft_ci::Status::Failed)
        .or_else(|| {
            jobs.iter()
                .find(|j| j.status == gitkraft_ci::Status::Failed)
        })
}

/// A model that answers from a queue, for tests of the code around it.
#[derive(Debug, Default)]
pub struct FakeLlm {
    answers: std::sync::Mutex<Vec<Result<String, AiError>>>,
    prompts: std::sync::Mutex<Vec<(String, String)>>,
}

impl FakeLlm {
    /// A model that gives `answer` once.
    #[must_use]
    pub fn saying(answer: &str) -> Self {
        Self {
            answers: std::sync::Mutex::new(vec![Ok(answer.to_string())]),
            prompts: std::sync::Mutex::default(),
        }
    }

    /// The `(system, user)` pairs it was asked.
    #[must_use]
    pub fn prompts(&self) -> Vec<(String, String)> {
        self.prompts.lock().map(|p| p.clone()).unwrap_or_default()
    }
}

impl crate::agent::ToolLlm for FakeLlm {
    async fn turn(
        &self,
        system: &str,
        history: &[crate::agent::Msg],
        _tools: &[crate::agent::ToolSpec],
    ) -> Result<crate::agent::Turn, AiError> {
        let user = match history.first() {
            Some(crate::agent::Msg::User(t)) => t.as_str(),
            _ => "",
        };
        self.complete(system, user)
            .await
            .map(crate::agent::Turn::Answer)
    }
}

impl Llm for FakeLlm {
    async fn complete(&self, system: &str, user: &str) -> Result<String, AiError> {
        if let Ok(mut p) = self.prompts.lock() {
            p.push((system.to_string(), user.to_string()));
        }
        self.answers
            .lock()
            .ok()
            .and_then(|mut a| (!a.is_empty()).then(|| a.remove(0)))
            .unwrap_or_else(|| Err(AiError::Transport("no answer queued".into())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitkraft_platforms::credentials::MemoryStore;
    use gitkraft_platforms::testing::FakeClient;

    fn no_env(_: &str) -> Option<String> {
        None
    }

    fn ctx(log: &str) -> FailureContext {
        FailureContext {
            repo: "github.com/o/r".into(),
            workflow: "CI".into(),
            job: "test".into(),
            branch: "main".into(),
            log: log.into(),
        }
    }

    #[test]
    fn credentials_are_masked_and_variables_are_not() {
        let log = "cloning with ghp_abcdefghijklmnopqrstuvwxyz0123456789\n\
                   Authorization: Bearer abc.def.ghi\n\
                   export API_KEY=hunter2hunter2\n\
                   token: ${{ secrets.X }}\n\
                   password=$DB_PASS\n\
                   AWS AKIAABCDEFGHIJKLMNOP used\n\
                   commit 0123456789abcdef0123456789abcdef01234567 failed";
        let r = redact(log);
        assert!(!r.contains("ghp_abc") && !r.contains("hunter2") && !r.contains("abc.def"));
        assert!(!r.contains("AKIAABCDEFGHIJKLMNOP"));
        assert!(r.contains("secrets.X") && r.contains("$DB_PASS"));
        assert!(r.contains("0123456789abcdef0123456789abcdef01234567"));
    }

    #[test]
    fn a_jwt_is_masked() {
        let jwt = format!(
            "eyJ{}.{}.{}",
            "a".repeat(20),
            "b".repeat(20),
            "c".repeat(20)
        );
        assert!(!redact(&format!("auth {jwt} ok")).contains("eyJ"));
    }

    #[test]
    fn a_short_log_is_kept_and_a_long_one_keeps_the_tail_and_the_first_error() {
        assert_eq!(focus("a\nb", 100), "a\nb");
        let mut log = String::from("start\n");
        log.push_str("error: early problem\n");
        for i in 0..2000 {
            log.push_str(&format!("noise line {i}\n"));
        }
        log.push_str("the very end\n");
        let f = focus(&log, 2000);
        assert!(f.chars().count() <= 2100, "{}", f.chars().count());
        assert!(f.contains("early problem") && f.contains("the very end"));
        assert!(f.contains("log cut"));
        assert!(!f.contains("noise line 5\n"));
    }

    #[test]
    fn a_picked_model_wins_over_the_environment_and_a_new_provider_brings_its_defaults() {
        let base = AiConfig::from_env(&|_: &str| None);
        assert_eq!(base.provider, Provider::Anthropic);
        let pick = AiChoice {
            provider: Some("openai".into()),
            ..AiChoice::default()
        };
        let c = pick.apply(base.clone());
        assert_eq!(
            (c.provider, c.model.as_str()),
            (Provider::OpenAi, "gpt-4o-mini")
        );
        let c = AiChoice {
            model: Some(" claude-opus-4-1 ".into()),
            ..AiChoice::default()
        }
        .apply(base);
        assert_eq!(c.model, "claude-opus-4-1");
    }

    #[test]
    fn tool_turns_are_read_and_written_in_both_dialects() {
        use crate::agent::{Msg, ToolCall, Turn};
        let a = json!({"content": [{"type":"text","text":"hm"},{"type":"tool_use","id":"t1","name":"list_files","input":{"dir":"src"}}]});
        let Some(Turn::Calls(_, c)) = turn_of(Provider::Anthropic, &a) else {
            panic!("calls")
        };
        assert_eq!(
            (c[0].id.as_str(), c[0].args["dir"].as_str()),
            ("t1", Some("src"))
        );
        let o = json!({"choices":[{"message":{"content":null,"tool_calls":[{"id":"c1","type":"function","function":{"name":"read_file","arguments":"{\"path\":\"a\"}"}}]}}]});
        let Some(Turn::Calls(_, c)) = turn_of(Provider::OpenAi, &o) else {
            panic!("calls")
        };
        assert_eq!(c[0].args["path"], "a");
        assert!(matches!(
            turn_of(
                Provider::OpenAi,
                &json!({"choices":[{"message":{"content":"x"}}]})
            ),
            Some(Turn::Answer(_))
        ));

        let remote = |p: &'static str| {
            Remote::new(
                DynClient::new(gitkraft_platforms::ReqwestClient::new().expect("http")),
                AiConfig::from_env(&move |n: &str| {
                    (n == "GITKRAFT_AI_PROVIDER").then(|| p.to_string())
                }),
                None,
            )
        };
        let call = ToolCall {
            id: "t1".into(),
            name: "list_files".into(),
            args: json!({}),
        };
        let h = [
            Msg::User("go".into()),
            Msg::Assistant(String::new(), vec![call]),
            Msg::Result("t1".into(), "list_files".into(), "a.txt".into()),
        ];
        let body = |r: &Remote| {
            serde_json::from_slice::<Value>(
                &r.agent_request("s", &h, &crate::agent::TOOLS)
                    .body
                    .expect("body"),
            )
            .expect("json")
        };
        let b = body(&remote("anthropic"));
        assert_eq!(b["tools"].as_array().map(Vec::len), Some(4));
        assert_eq!(b["messages"][2]["content"][0]["type"], "tool_result");
        let b = body(&remote("openai"));
        assert_eq!(b["messages"][3]["role"], "tool");
        assert_eq!(
            b["messages"][2]["tool_calls"][0]["function"]["name"],
            "list_files"
        );
    }

    #[test]
    fn model_lists_are_read_from_openai_anthropic_and_ollama_shapes() {
        let v = json!({"data": [{"id": "b"}, {"id": "a"}, {"id": "a"}]});
        assert_eq!(models_of(&v), ["a", "b"]);
        assert_eq!(
            models_of(&json!({"models": [{"name": "llama3:8b"}]})),
            ["llama3:8b"]
        );
        assert!(models_of(&json!({"error": "x"})).is_empty());
    }

    #[test]
    fn config_follows_the_environment() {
        let env = |k: &str| (k == "OPENAI_API_KEY").then(|| "k".to_string());
        assert_eq!(AiConfig::from_env(&env).provider, Provider::OpenAi);
        assert_eq!(AiConfig::from_env(&no_env).provider, Provider::Anthropic);
        let env = |k: &str| match k {
            "GITKRAFT_AI_BASE_URL" => Some("http://localhost:11434/v1/".to_string()),
            "GITKRAFT_AI_PROVIDER" => Some("ollama".to_string()),
            "GITKRAFT_AI_MODEL" => Some("llama3".to_string()),
            _ => None,
        };
        let c = AiConfig::from_env(&env);
        assert_eq!(c.base_url, "http://localhost:11434/v1");
        assert!(c.is_local() && c.model == "llama3");
    }

    #[test]
    fn the_key_comes_from_the_environment_then_the_keyring_and_a_remote_one_is_required() {
        let c = AiConfig::from_env(&no_env);
        let store = MemoryStore::default();
        let err = c.key(&no_env, &store).expect_err("no key");
        assert!(
            err.to_string().contains("ANTHROPIC_API_KEY") && err.to_string().contains("ai-key")
        );
        store
            .set("ai.anthropic", &Secret::new("from-keyring"))
            .expect("set");
        assert_eq!(
            c.key(&no_env, &store).expect("ok").expect("key").expose(),
            "from-keyring"
        );
        let env = |k: &str| (k == "ANTHROPIC_API_KEY").then(|| " from-env ".to_string());
        assert_eq!(
            c.key(&env, &store).expect("ok").expect("key").expose(),
            "from-env"
        );
        let local = AiConfig {
            base_url: "http://127.0.0.1:1234/v1".into(),
            ..AiConfig::from_env(&no_env)
        };
        assert_eq!(local.key(&no_env, &MemoryStore::default()), Ok(None));
    }

    #[tokio::test]
    async fn anthropic_is_called_with_its_headers_and_the_text_is_returned() {
        let fake = FakeClient::new();
        fake.push_json(
            "https://api.anthropic.com/v1/messages",
            r#"{"content":[{"type":"text","text":"Cause: a"},{"type":"text","text":" b"}]}"#,
        );
        let cfg = AiConfig::from_env(&no_env);
        let llm = Remote::new(DynClient::new(fake.clone()), cfg, Some(Secret::new("K")));
        let out = explain_failure(&llm, &ctx("error: boom ghp_abcdefghijklmnopqrstuv"))
            .await
            .expect("answer");
        assert_eq!(out, "Cause: a b");
        let sent = &fake.requests()[0];
        let has = |n: &str, v: &str| sent.headers.iter().any(|(k, x)| k == n && x == v);
        assert!(has("x-api-key", "K") && has("anthropic-version", "2023-06-01"));
        let body = String::from_utf8_lossy(sent.body.as_deref().unwrap_or_default()).into_owned();
        assert!(body.contains("boom") && body.contains("claude-sonnet"));
        assert!(
            !body.contains("ghp_abc"),
            "secret left in the prompt: {body}"
        );
    }

    #[tokio::test]
    async fn an_openai_compatible_server_works_without_a_key() {
        let fake = FakeClient::new();
        fake.push_json(
            "http://localhost:11434/v1/chat/completions",
            r#"{"choices":[{"message":{"content":" fixed "}}]}"#,
        );
        let env = |k: &str| match k {
            "GITKRAFT_AI_BASE_URL" => Some("http://localhost:11434/v1".to_string()),
            "GITKRAFT_AI_PROVIDER" => Some("openai".to_string()),
            _ => None,
        };
        let llm = Remote::new(DynClient::new(fake.clone()), AiConfig::from_env(&env), None);
        assert_eq!(llm.complete("s", "u").await.as_deref(), Ok("fixed"));
        assert!(
            !fake.requests()[0]
                .headers
                .iter()
                .any(|(k, _)| k == "authorization")
        );
    }

    #[tokio::test]
    async fn a_refusal_carries_the_providers_message() {
        let fake = FakeClient::new();
        fake.push_status(
            "https://api.anthropic.com/v1/messages",
            401,
            r#"{"error":{"message":"invalid x-api-key"}}"#,
        );
        let llm = Remote::new(
            DynClient::new(fake),
            AiConfig::from_env(&no_env),
            Some(Secret::new("bad")),
        );
        assert_eq!(
            llm.complete("s", "u").await,
            Err(AiError::Provider(401, "invalid x-api-key".into()))
        );
    }

    #[tokio::test]
    async fn the_failure_prompt_names_the_job_and_the_fake_records_it() {
        let llm = FakeLlm::saying("ok");
        assert_eq!(
            explain_failure(&llm, &ctx("error: x")).await.as_deref(),
            Ok("ok")
        );
        let (system, user) = &llm.prompts()[0];
        assert!(
            system.contains("Cause") && user.contains("Job: test") && user.contains("error: x")
        );
    }

    #[test]
    fn the_job_to_explain_is_the_wanted_one_if_it_failed_else_the_first_failed() {
        use gitkraft_ci::{Job, Status};
        let job = |id, status| Job {
            id,
            status,
            ..Job::default()
        };
        let jobs = [
            job(1, Status::Success),
            job(2, Status::Failed),
            job(3, Status::Failed),
        ];
        assert_eq!(failed_job(&jobs, Some(3)).map(|j| j.id), Some(3));
        assert_eq!(
            failed_job(&jobs, Some(1)).map(|j| j.id),
            Some(2),
            "it passed"
        );
        assert_eq!(failed_job(&jobs, None).map(|j| j.id), Some(2));
        assert_eq!(failed_job(&jobs[..1], None).map(|j| j.id), None);
    }

    #[test]
    fn each_preset_has_its_own_key_and_local_ones_need_none() {
        let store = MemoryStore::default();
        let groq = Preset::parse("groq").expect("preset");
        let cfg = AiConfig {
            provider: groq.provider,
            model: String::new(),
            base_url: groq.base_url.into(),
        };
        let none = |_: &str| None;
        assert!(cfg.key(&none, &store).is_err());
        groq.save_key_with(&store, " k1 ");
        assert_eq!(
            cfg.key(&none, &store).expect("ok").expect("k").expose(),
            "k1"
        );
        let env = |n: &str| (n == "GROQ_API_KEY").then(|| "fromenv".to_string());
        assert_eq!(
            cfg.key(&env, &store).expect("ok").expect("k").expose(),
            "fromenv"
        );
        let ollama = Preset::parse("ollama").expect("preset");
        assert!(ollama.is_local());
        assert_eq!(
            Preset::of_url("https://api.groq.com/openai/v1/"),
            Some(groq)
        );
    }

    #[test]
    fn each_provider_remembers_its_default_model() {
        let groq = Preset::parse("groq").expect("preset");
        let ollama = Preset::parse("ollama").expect("preset");
        let mut c = AiChoice::default();
        c.pick_preset(&groq);
        assert_eq!(c.model.as_deref(), Some(groq.model));
        c.set_model(&groq, "llama-3.1-8b-instant");
        c.pick_preset(&ollama);
        assert_eq!(c.model.as_deref(), Some(ollama.model));
        c.pick_preset(&groq);
        assert_eq!(c.model.as_deref(), Some("llama-3.1-8b-instant"));
        assert_eq!(c.base_url.as_deref(), Some(groq.base_url));
    }
}
