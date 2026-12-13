//! Signing in to a forge from a front-end: the OAuth device flow, split in the two halves a screen
//! needs (show the code, then wait), ending with the token in the system keyring.
//!
//! GitHub needs an OAuth application's client id. Without one of your own (`accounts.toml`,
//! `GITKRAFT_OAUTH_CLIENT_ID`) the public client id of the GitHub CLI is used, so the sign-in works
//! out of the box; GitHub then shows "GitHub CLI" on the approval page.

use gitkraft_platforms::credentials::{SecretStore, SystemKeyring};
use gitkraft_platforms::oauth::{self, DeviceCode};
use gitkraft_platforms::{Account, Backend, HttpClient, PlatformKind};

use crate::accounts::{AccountsFile, oauth_client_id};

/// The public OAuth client id of the GitHub CLI.
pub const GITHUB_CLI_CLIENT_ID: &str = "178c6fc778ccc68e1d6a";

/// The client id to use for `host`: your own, else the GitHub CLI's for github.com.
#[must_use]
pub fn client_id_for(host: &str, file: &AccountsFile) -> Option<String> {
    oauth_client_id(host, None, |n| std::env::var(n).ok(), file).or_else(|| {
        host.eq_ignore_ascii_case("github.com")
            .then(|| GITHUB_CLI_CLIENT_ID.to_string())
    })
}

/// A sign-in waiting for the user to approve it in the browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    /// The platform host.
    pub host: String,
    /// Its platform.
    pub kind: PlatformKind,
    /// The OAuth application.
    pub client_id: String,
    /// What the user must type, and where.
    pub code: DeviceCode,
}

/// Asks the platform for a device code.
///
/// # Errors
/// An unknown platform, no client id, or the platform refuses.
pub async fn begin<C: HttpClient>(client: &C, host: &str) -> Result<Pending, String> {
    let host = host.trim().to_ascii_lowercase();
    let file = AccountsFile::saved_or_default();
    let kind = file
        .host_map()
        .detect(&host)
        .or_else(|| (host == "github.com").then_some(PlatformKind::GitHub))
        .or_else(|| (host == "gitlab.com").then_some(PlatformKind::GitLab))
        .ok_or_else(|| format!("unknown platform for {host}: add it to accounts.toml"))?;
    let client_id = client_id_for(&host, &file).ok_or_else(|| {
        format!("no OAuth client id for {host}: set oauth_client_id in accounts.toml, or sign in with a token")
    })?;
    let code = oauth::start(client, kind, &host, &client_id, oauth::default_scopes(kind))
        .await
        .map_err(|e| format!("{host}: {e}"))?;
    Ok(Pending {
        host,
        kind,
        client_id,
        code,
    })
}

/// Waits for the approval, checks the token works and keeps it in the keyring. Returns the login.
///
/// # Errors
/// Declined, expired, or the token cannot be stored.
pub async fn finish<C: HttpClient + Clone>(client: &C, p: &Pending) -> Result<String, String> {
    let secret = oauth::wait(client, p.kind, &p.host, &p.client_id, &p.code, 1.0)
        .await
        .map_err(|e| format!("{}: {e}", p.host))?;
    let account = Account::new(p.kind, p.host.clone()).with_token(secret.clone());
    let me = Backend::new(&account, client.clone())
        .current_user()
        .await
        .map_err(|e| format!("{} rejected the token: {e}", p.host))?;
    SystemKeyring.set(&p.host, &secret).map_err(|e| {
        format!(
            "signed in as {} but could not store the token: {e}",
            me.login
        )
    })?;
    Ok(me.login)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_falls_back_to_the_cli_client_and_others_do_not() {
        let file = AccountsFile::default();
        if std::env::var("GITKRAFT_OAUTH_CLIENT_ID").is_err() {
            assert_eq!(
                client_id_for("github.com", &file).as_deref(),
                Some(GITHUB_CLI_CLIENT_ID)
            );
            assert_eq!(client_id_for("gitlab.com", &file), None);
        }
    }
}
