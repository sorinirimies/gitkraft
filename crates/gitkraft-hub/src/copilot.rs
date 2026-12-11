//! Sign in with GitHub Copilot, the way editors do: a device code is shown, the user approves it
//! on github.com, and GitHub hands back a token that is traded for a short-lived Copilot token.
//!
//! This is the sign-in the Copilot editor plugins use (same public client id), not a documented
//! public API: GitHub may change it. The long-lived GitHub token lives in the keyring under
//! `ai.copilot`; the Copilot token is fetched again for every use and never stored.

use gitkraft_platforms::DynClient;
use gitkraft_platforms::http::{HttpClient, Method, Request};
use serde_json::Value;

/// The client id of the Copilot editor plugins.
pub const CLIENT_ID: &str = "Iv1.b507a08c87ecfe98";

/// Headers the Copilot endpoints expect.
pub const HEADERS: [(&str, &str); 4] = [
    ("user-agent", "GitHubCopilotChat/0.35.0"),
    ("editor-version", "vscode/1.107.0"),
    ("editor-plugin-version", "copilot-chat/0.35.0"),
    ("copilot-integration-id", "vscode-chat"),
];

const FALLBACK_BASE: &str = "https://api.individual.githubcopilot.com";

/// Whether `url` is a Copilot endpoint (which wants [`HEADERS`]).
#[must_use]
pub fn is_copilot_url(url: &str) -> bool {
    url.contains("githubcopilot.com")
}

/// What the user must do to approve the sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// Secret half, used to poll.
    pub device_code: String,
    /// The short code to type on the page.
    pub user_code: String,
    /// The page to open.
    pub verification_uri: String,
    /// Seconds between polls.
    pub interval: u64,
    /// Seconds until the code dies.
    pub expires_in: u64,
}

/// One answer of the poll.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Poll {
    /// Not approved yet.
    Pending,
    /// Poll slower: the new interval in seconds.
    SlowDown(u64),
    /// Approved: the GitHub token.
    Done(String),
}

/// A Copilot token and the endpoint it belongs to.
#[derive(Debug, Clone)]
pub struct Session {
    /// Bearer token, valid for about half an hour.
    pub token: String,
    /// Where to send chat requests.
    pub base_url: String,
}

fn post(url: &str, form: &str) -> Request {
    Request {
        method: Method::Post,
        url: url.into(),
        headers: vec![
            ("accept".into(), "application/json".into()),
            (
                "content-type".into(),
                "application/x-www-form-urlencoded".into(),
            ),
            ("user-agent".into(), HEADERS[0].1.into()),
        ],
        body: Some(form.as_bytes().to_vec()),
    }
}

async fn json_of(client: &DynClient, req: Request) -> Result<Value, String> {
    let res = client.send(req).await.map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_slice(&res.body).unwrap_or(Value::Null);
    if (200..300).contains(&res.status) {
        Ok(v)
    } else {
        Err(format!(
            "GitHub answered {}: {}",
            res.status,
            res.text().chars().take(120).collect::<String>()
        ))
    }
}

/// Asks GitHub for a device code.
///
/// # Errors
/// The network fails or GitHub refuses.
pub async fn start(client: &DynClient) -> Result<Device, String> {
    let v = json_of(
        client,
        post(
            "https://github.com/login/device/code",
            &format!("client_id={CLIENT_ID}&scope=read%3Auser"),
        ),
    )
    .await?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    Ok(Device {
        device_code: s("device_code").ok_or("no device code in the answer")?,
        user_code: s("user_code").ok_or("no user code in the answer")?,
        verification_uri: s("verification_uri")
            .unwrap_or_else(|| "https://github.com/login/device".into()),
        interval: v
            .get("interval")
            .and_then(Value::as_u64)
            .unwrap_or(5)
            .max(1),
        expires_in: v.get("expires_in").and_then(Value::as_u64).unwrap_or(900),
    })
}

/// Asks once whether the code was approved.
///
/// # Errors
/// The code expired or was refused, or the network fails.
pub async fn poll(client: &DynClient, device_code: &str) -> Result<Poll, String> {
    let v = json_of(
        client,
        post(
            "https://github.com/login/oauth/access_token",
            &format!(
                "client_id={CLIENT_ID}&device_code={device_code}\
                 &grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code"
            ),
        ),
    )
    .await?;
    if let Some(t) = v.get("access_token").and_then(Value::as_str) {
        return Ok(Poll::Done(t.to_string()));
    }
    match v.get("error").and_then(Value::as_str) {
        Some("authorization_pending") => Ok(Poll::Pending),
        Some("slow_down") => Ok(Poll::SlowDown(
            v.get("interval").and_then(Value::as_u64).unwrap_or(10),
        )),
        Some("expired_token") => Err("the code expired: start the sign-in again".into()),
        Some("access_denied") => Err("sign-in refused on github.com".into()),
        Some(e) => Err(format!("sign-in failed: {e}")),
        None => Err("unexpected answer from GitHub".into()),
    }
}

/// The API base URL a Copilot token names (`proxy-ep=proxy.x.githubcopilot.com`).
#[must_use]
pub fn base_url_of(token: &str) -> Option<String> {
    let host = token
        .split(';')
        .find_map(|p| p.strip_prefix("proxy-ep="))?
        .replacen("proxy.", "api.", 1);
    Some(format!("https://{host}"))
}

/// Trades the GitHub token for a Copilot token.
///
/// # Errors
/// The network fails, or the account has no Copilot access.
pub async fn session(client: &DynClient, github_token: &str) -> Result<Session, String> {
    let mut req = Request::get("https://api.github.com/copilot_internal/v2/token")
        .header("accept", "application/json")
        .header("authorization", format!("Bearer {github_token}"));
    for (k, v) in HEADERS {
        req = req.header(k, v);
    }
    let v = json_of(client, req).await?;
    let token = v
        .get("token")
        .and_then(Value::as_str)
        .ok_or("no Copilot token: does this account have Copilot?")?
        .to_string();
    let base_url = base_url_of(&token).unwrap_or_else(|| FALLBACK_BASE.into());
    Ok(Session { token, base_url })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_endpoint_comes_from_the_token() {
        assert_eq!(
            base_url_of("tid=1;exp=2;proxy-ep=proxy.business.githubcopilot.com;x=y").as_deref(),
            Some("https://api.business.githubcopilot.com")
        );
        assert_eq!(base_url_of("tid=1"), None);
        assert!(is_copilot_url("https://api.individual.githubcopilot.com"));
        assert!(!is_copilot_url("https://api.openai.com/v1"));
    }
}
