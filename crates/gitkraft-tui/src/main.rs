use clap::Parser;
use gitkraft_tui::forge_cli::{Cmd, Session};

/// Runs a command that prints and exits. A usage error exits 2, a failure 1.
fn run_command(cmd: Cmd) -> anyhow::Result<()> {
    fn usage(e: String) -> ! {
        eprintln!("{e}");
        std::process::exit(2);
    }
    fn print(r: anyhow::Result<String>) -> anyhow::Result<()> {
        match r {
            Ok(text) => {
                print!("{text}");
                Ok(())
            }
            Err(e) => {
                eprintln!("error: {e:#}");
                std::process::exit(1);
            }
        }
    }
    let with = |word: &str, args: Vec<String>| {
        std::iter::once(word.to_string())
            .chain(args)
            .collect::<Vec<_>>()
    };
    match cmd {
        Cmd::Notify { args } => {
            let c = gitkraft_tui::notify_cli::parse(&args).unwrap_or_else(|e| usage(e));
            print(gitkraft_tui::notify_cli::run(c))
        }
        Cmd::Autostart { args } => {
            let c = gitkraft_tui::autostart_cli::parse(&args).unwrap_or_else(|e| usage(e));
            print(gitkraft_tui::autostart_cli::run(c))
        }
        Cmd::Agents { args } => {
            let cli = gitkraft_tui::agents_cli::parse(&args).unwrap_or_else(|e| usage(e));
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?;
            print(rt.block_on(gitkraft_tui::agents_cli::run(cli)))
        }
        Cmd::Login { args } => {
            let c =
                gitkraft_tui::auth_cli::parse(&with("login", args)).unwrap_or_else(|e| usage(e));
            print(gitkraft_tui::auth_cli::run(c))
        }
        Cmd::Logout { args } => {
            let c =
                gitkraft_tui::auth_cli::parse(&with("logout", args)).unwrap_or_else(|e| usage(e));
            print(gitkraft_tui::auth_cli::run(c))
        }
        Cmd::Clone { args } => {
            let c = gitkraft_tui::clone_cli::parse(&args).unwrap_or_else(|e| usage(e));
            print(gitkraft_tui::clone_cli::run(c))
        }
        Cmd::Ssh { args } => {
            let c = gitkraft_tui::ssh_cli::parse(&args).unwrap_or_else(|e| usage(e));
            print(gitkraft_tui::ssh_cli::run(c))
        }
        Cmd::CommitMessage {
            dry_run,
            init,
            json,
        } => print(gitkraft_tui::ai_cli::run(
            &std::env::current_dir()?,
            dry_run,
            init,
            json,
        )),
        Cmd::AiKey { provider } => print(ai_key(&provider)),
        Cmd::AiLogin => print(ai_login()),
        Cmd::Ai { who, model } => print(ai_pick(who.as_deref(), model)),
        Cmd::Completions { shell } => {
            print!("{}", gitkraft_tui::forge_cli::completions(shell));
            Ok(())
        }
        Cmd::Forge(f) => {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?;
            print(rt.block_on(async {
                let cwd = std::env::current_dir()?;
                Session::connect(cwd, f.repo_flag()).await?.run(&f).await
            }))
        }
    }
}

/// Reads a key from stdin and files it in the keyring.
fn ai_key(provider: &str) -> anyhow::Result<String> {
    let p = gitkraft_hub::ai::Preset::parse(provider).ok_or_else(|| {
        let ids: Vec<_> = gitkraft_hub::ai::Preset::ALL.iter().map(|p| p.id).collect();
        anyhow::anyhow!("provider must be one of: {}", ids.join(", "))
    })?;
    let mut key = String::new();
    std::io::stdin().read_line(&mut key)?;
    let key = key.trim();
    if key.is_empty() {
        anyhow::bail!("no key on stdin: `pbpaste | gitkraft-tui ai-key {}`", p.id);
    }
    p.save_key(key).map_err(|e| anyhow::anyhow!(e))?;
    Ok(format!(
        "stored the {} key in the system keyring\n",
        p.label
    ))
}

/// Lists who can answer the AI features, or picks one.
fn ai_pick(who: Option<&str>, model: Option<String>) -> anyhow::Result<String> {
    use gitkraft_hub::agent_watch::HarnessKind;
    use gitkraft_hub::ai::{AiChoice, Preset};
    use gitkraft_hub::assistant::{Agent, catalog};
    let Some(who) = who else {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let found = rt.block_on(async {
            let Ok(http) = gitkraft_platforms::ReqwestClient::new() else {
                return Vec::new();
            };
            gitkraft_hub::ai::discover(gitkraft_platforms::DynClient::new(http)).await
        });
        let choice = AiChoice::load();
        let now = choice
            .harness
            .clone()
            .or(choice.provider.clone())
            .unwrap_or_default();
        let mut out = String::new();
        for i in catalog(Some(&found), true) {
            let id = match i.agent {
                Agent::Provider(p) => p.id.to_string(),
                Agent::Harness(h) => h.name().to_string(),
            };
            let mark = if id == now { "*" } else { " " };
            out.push_str(&format!("{mark} {id:<12} {i}\n"));
        }
        out.push_str("\nchoose: gitkraft-tui ai <id> [--model M]   (* = chosen)\n");
        return Ok(out);
    };
    let mut choice = AiChoice::load();
    if let Some(p) = Preset::parse(who) {
        choice.pick_preset(&p);
        if let Some(m) = model.filter(|m| !m.trim().is_empty()) {
            choice.set_model(&p, &m);
        }
    } else if let Some(h) =
        HarnessKind::parse(who).filter(|h| h.headless() && *h != HarnessKind::Builtin)
    {
        choice.pick_harness(h.name(), model);
    } else {
        anyhow::bail!("unknown `{who}`: run `gitkraft-tui ai` to see the choices");
    }
    choice.save().map_err(|e| anyhow::anyhow!(e))?;
    Ok(format!("AI drafts now use {who}\n"))
}

/// GitHub Copilot sign-in: shows the code, waits for the approval, files the token in the keyring.
fn ai_login() -> anyhow::Result<String> {
    use gitkraft_hub::copilot::{self, Poll};
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let http = gitkraft_platforms::ReqwestClient::new().map_err(|e| anyhow::anyhow!(e))?;
        let client = gitkraft_platforms::DynClient::new(http);
        let d = copilot::start(&client)
            .await
            .map_err(|e| anyhow::anyhow!(e))?;
        eprintln!(
            "Open {} and enter the code: {}",
            d.verification_uri, d.user_code
        );
        let _ = gitkraft_hub::browser::open(&d.verification_uri);
        let mut every = d.interval;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(d.expires_in);
        while std::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_secs(every)).await;
            match copilot::poll(&client, &d.device_code)
                .await
                .map_err(|e| anyhow::anyhow!(e))?
            {
                Poll::Pending => {}
                Poll::SlowDown(n) => every = n.max(every + 5),
                Poll::Done(token) => {
                    gitkraft_hub::ai::Preset::parse("copilot")
                        .ok_or_else(|| anyhow::anyhow!("no copilot preset"))?
                        .save_key(&token)
                        .map_err(|e| anyhow::anyhow!(e))?;
                    return Ok(
                        "signed in to GitHub Copilot; now run `gitkraft-tui ai copilot`\n"
                            .to_string(),
                    );
                }
            }
        }
        anyhow::bail!("the code expired: run it again")
    })
}

fn main() -> anyhow::Result<()> {
    gitkraft_core::limit_git_memory();

    let cli = gitkraft_tui::forge_cli::Cli::parse();
    if let Some(cmd) = cli.command {
        return run_command(cmd);
    }

    if cli.list_themes {
        for n in gitkraft_tui::cli::theme_names() {
            println!("{n}");
        }
        return Ok(());
    }
    if let Some(name) = &cli.theme {
        match gitkraft_tui::cli::resolve_theme(name) {
            Some(saved) => {
                let _ = gitkraft_core::features::persistence::save_theme_tui(saved);
            }
            None => {
                eprintln!("unknown theme '{name}' (try --list-themes)");
                std::process::exit(2);
            }
        }
    }

    // Try to pick up a repo path from the first CLI argument, or fall back to
    // the current working directory if it looks like a Git repository.
    let repo_path = cli.repo_path.or_else(|| {
        let cwd = std::env::current_dir().ok()?;
        // Check if cwd (or any ancestor) contains a .git dir
        if cwd.join(".git").exists() {
            Some(cwd)
        } else {
            None
        }
    });

    gitkraft_tui::run(repo_path)
}
