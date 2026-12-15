//! The pages. Each is a plain GET; the data comes from [`Session`], the markup is Topcoat.

use chrono::{Duration, Utc};
use gitkraft_ci::annotations::{Severity, extract};
use gitkraft_ci::log::parse_log;
use gitkraft_ci::model::Status;
use gitkraft_ci::timing::{format_seconds, gantt, job_seconds};
use gitkraft_hub::SectionData;
use gitkraft_platforms::model::{
    ChecksState, ItemState, NotificationReason, ReviewVerdict, SubjectKind,
};
use gitkraft_platforms::{RepoId, url_encode};
use gitkraft_settings::notify::{StatusInput, status};
use topcoat::{
    Result,
    context::{Cx, app_context},
    router::{
        Body,
        error::not_found,
        page, query_params,
        response::{IntoResponse, Response},
        route,
    },
    view::{Child, Unescaped, View, component, view},
};

use crate::render;
use crate::session::Session;
use crate::style::SCRIPT;

/// One entry of the top navigation.
#[derive(Debug, Clone)]
pub struct NavItem {
    /// Link target.
    pub href: String,
    /// Text.
    pub label: String,
    /// The current page.
    pub on: bool,
}

/// One row of a dashboard list, whatever the section kind.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Row {
    /// Where the row links to.
    pub href: String,
    /// A one-character state mark.
    pub mark: &'static str,
    /// CSS class of the mark.
    pub class: &'static str,
    /// Main text.
    pub title: String,
    /// Secondary text.
    pub meta: String,
    /// Labels as `(name, hex colour)`.
    pub labels: Vec<(String, String)>,
    /// Short facts shown after the title: comments, size, conflicts.
    pub facts: Vec<String>,
}

/// `(name, colour)` of labels; a colour that is not 3 or 6 hex digits becomes grey.
fn label_chips(labels: &[gitkraft_platforms::model::Label]) -> Vec<(String, String)> {
    labels
        .iter()
        .map(|l| {
            let c = l.color.trim_start_matches('#');
            let ok = matches!(c.len(), 3 | 6) && c.chars().all(|x| x.is_ascii_hexdigit());
            (
                l.name.clone(),
                if ok { c.to_string() } else { "8b8b9b".into() },
            )
        })
        .collect()
}

fn item_href(path: &str, repo: &RepoId, number: u64) -> String {
    format!("{path}?repo={}&n={number}", url_encode(&repo.key()))
}

pub(crate) fn ago(dt: Option<chrono::DateTime<Utc>>) -> String {
    dt.map(gitkraft_core_relative).unwrap_or_default()
}

fn gitkraft_core_relative(dt: chrono::DateTime<Utc>) -> String {
    let d = Utc::now() - dt;
    match () {
        () if d < Duration::minutes(1) => "just now".into(),
        () if d < Duration::hours(1) => format!("{}m ago", d.num_minutes()),
        () if d < Duration::days(1) => format!("{}h ago", d.num_hours()),
        () if d < Duration::days(60) => format!("{}d ago", d.num_days()),
        () => format!("{}mo ago", d.num_days() / 30),
    }
}

fn state_mark(s: ItemState) -> (&'static str, &'static str) {
    match s {
        ItemState::Open => ("●", "ok"),
        ItemState::Merged => ("●", "acc"),
        ItemState::Closed => ("●", "err"),
    }
}

fn run_mark(s: Status) -> (&'static str, &'static str) {
    let class = match s {
        Status::Success => "ok",
        Status::Failed => "err",
        Status::Running => "warn",
        Status::Cancelled | Status::Skipped => "mu",
        Status::Queued | Status::Waiting | Status::Manual => "acc",
    };
    (s.glyph(false), class)
}

/// The rows of a section.
pub fn rows_of(data: &SectionData) -> Vec<Row> {
    rows_in(data, false)
}

/// The rows of a section; with `multi` (a project on several forges) each row names its forge and a
/// run shows how the same commit fared on the others.
pub fn rows_in(data: &SectionData, multi: bool) -> Vec<Row> {
    let forge = |repo: &RepoId| {
        if multi {
            format!(" @{}", gitkraft_hub::project::short_host(&repo.host))
        } else {
            String::new()
        }
    };
    match data {
        SectionData::Prs(r) => r
            .items
            .iter()
            .map(|p| {
                let (mark, class) = match (p.state, p.checks) {
                    (ItemState::Open, Some(ChecksState::Failure)) => ("✘", "err"),
                    (ItemState::Open, Some(ChecksState::Pending)) => ("●", "warn"),
                    (ItemState::Open, _) if p.draft => ("◌", "mu"),
                    (s, _) => state_mark(s),
                };
                let mut facts = Vec::new();
                if p.draft {
                    facts.push("draft".to_string());
                }
                if p.mergeable == Some(false) {
                    facts.push("⚠ conflicts".to_string());
                }
                if let (Some(a), Some(d)) = (p.additions, p.deletions) {
                    facts.push(format!("+{a} −{d}"));
                }
                if p.comments > 0 {
                    facts.push(format!("💬 {}", p.comments));
                }
                Row {
                    href: item_href("/pr", &p.repo, p.number),
                    mark,
                    class,
                    title: format!("#{} {}", p.number, p.title),
                    meta: format!(
                        "{}{} · {} · {}",
                        p.repo.full_name(),
                        forge(&p.repo),
                        p.author.login,
                        ago(p.updated_at)
                    ),
                    labels: label_chips(&p.labels),
                    facts,
                }
            })
            .collect(),
        SectionData::Issues(r) => r
            .items
            .iter()
            .map(|i| {
                let (mark, class) = state_mark(i.state);
                Row {
                    href: item_href("/issue", &i.repo, i.number),
                    mark,
                    class,
                    title: format!("#{} {}", i.number, i.title),
                    meta: format!(
                        "{}{} · {} · {}",
                        i.repo.full_name(),
                        forge(&i.repo),
                        i.author.login,
                        ago(i.updated_at)
                    ),
                    labels: label_chips(&i.labels),
                    facts: if i.comments > 0 {
                        vec![format!("💬 {}", i.comments)]
                    } else {
                        Vec::new()
                    },
                }
            })
            .collect(),
        SectionData::Runs(r) => r
            .items
            .iter()
            .map(|run| {
                let (mark, class) = run_mark(run.status);
                Row {
                    href: format!("/ci/run?repo={}&id={}", url_encode(&run.repo.key()), run.id),
                    mark,
                    class,
                    title: format!(
                        "{} #{} · {} · {}",
                        run.name, run.number, run.branch, run.title
                    ),
                    meta: {
                        let mirrors: String = if multi {
                            gitkraft_hub::project::mirror_siblings(&r.items, run)
                                .into_iter()
                                .map(|o| {
                                    format!(
                                        " {} {}",
                                        gitkraft_hub::project::short_host(&o.repo.host),
                                        o.status.glyph(false)
                                    )
                                })
                                .collect()
                        } else {
                            String::new()
                        };
                        let mirrors = if mirrors.is_empty() {
                            mirrors
                        } else {
                            format!(" · ≡{mirrors}")
                        };
                        format!(
                            "{}{} · {}{mirrors}",
                            run.actor,
                            forge(&run.repo),
                            ago(run.created_at)
                        )
                    },
                    ..Row::default()
                }
            })
            .collect(),
        SectionData::Inbox(r) => r
            .items
            .iter()
            .map(|n| {
                let (mark, class) = if n.unread {
                    ("●", "acc")
                } else {
                    ("○", "mu")
                };
                let href = match (&n.repo, n.number, n.kind) {
                    (Some(repo), Some(num), SubjectKind::PullRequest) => {
                        item_href("/pr", repo, num)
                    }
                    (Some(repo), Some(num), SubjectKind::Issue) => item_href("/issue", repo, num),
                    _ => n.url.clone(),
                };
                let why = match n.reason {
                    NotificationReason::ReviewRequested => "review requested",
                    NotificationReason::Mention => "mention",
                    NotificationReason::Assigned => "assigned",
                    NotificationReason::Comment => "comment",
                    NotificationReason::CiActivity => "CI",
                    NotificationReason::Subscribed | NotificationReason::Other => "watching",
                };
                Row {
                    href,
                    mark,
                    class,
                    title: n.title.clone(),
                    meta: format!(
                        "{why} · {} · {}",
                        n.repo.as_ref().map(RepoId::full_name).unwrap_or_default(),
                        ago(n.updated_at)
                    ),
                    ..Row::default()
                }
            })
            .collect(),
    }
}

pub(crate) fn nav(session: &Session, active: &str) -> Vec<NavItem> {
    let unseen = session.with_agents(|a| {
        a.reload();
        a.unseen()
    });
    let mut items: Vec<NavItem> = session
        .dashboard()
        .visible()
        .map(|(i, s)| NavItem {
            href: format!("/?s={i}"),
            label: s.name.clone(),
            on: active == format!("s{i}"),
        })
        .collect();
    for (key, href, label) in [
        ("git", "/git", "Repository"),
        ("pulse", "/pulse", "Pulse"),
        ("inbox", "/inbox", "Inbox"),
        ("community", "/community", "Discussions & wiki"),
        ("keys", "/keys", "SSH keys"),
        ("account", "/account", "Sign in"),
        ("agents", "/agents", "Routines"),
        ("notify", "/notify", "🔔 Notifications"),
    ] {
        // The dashboard's own Inbox section already shows the same list.
        if key == "inbox"
            && session
                .dashboard()
                .visible()
                .any(|(_, s)| s.kind == gitkraft_settings::dashboard::SectionKind::Inbox)
        {
            continue;
        }
        items.push(NavItem {
            href: href.into(),
            label: if key == "agents" && unseen > 0 {
                format!("{label} ●{unseen}")
            } else {
                label.into()
            },
            on: active == key,
        });
    }
    items
}

/// The page frame.
#[component]
pub(crate) async fn shell(
    title: String,
    nav: Vec<NavItem>,
    vars: String,
    token: String,
    child: Child<'_>,
) -> Result<impl View> {
    Ok(view! {
        <!DOCTYPE html>
        <html lang="en">
            <head>
                <meta charset="utf-8">
                <meta name="viewport" content="width=device-width, initial-scale=1">
                <meta name="gk-token" content=(token)>
                <title>(title)</title>
                <style>(vars)</style>
                <link rel="stylesheet" href="/style.css">
                (Unescaped::new_unchecked(format!("<script>const GK_THEMES={};{SCRIPT}</script>", render::theme_names_json())))
            </head>
            <body>
                <header class="top">
                    <span class="brand">"GitKraft"</span>
                    <nav>
                        for n in nav {
                            <a href=(n.href) class=(if n.on { "on" } else { "" })>(n.label)</a>
                        }
                    </nav>
                </header>
                <main>(child)</main>
            </body>
        </html>
    })
}

#[derive(Debug)]
#[topcoat::router::query_params(error = redirect("/"))]
pub struct SectionParams {
    /// Index into the dashboard.
    pub s: Option<String>,
    /// A remote's name: only that forge (default: all of them).
    pub r: Option<String>,
}

/// One entry of the remote switcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeChip {
    /// `all remotes` or `codeberg ↑1`.
    pub label: String,
    /// Where it links to.
    pub href: String,
    /// CSS class: `on` for the shown one.
    pub class: &'static str,
}

/// The switcher of a project on several forges; empty for a single forge.
pub fn scope_chips(
    session: &Session,
    section: Option<usize>,
    current: Option<&str>,
) -> Vec<ScopeChip> {
    let project = session.project();
    if !project.is_multi() {
        return Vec::new();
    }
    let sync = session.sync();
    let link = |r: Option<&str>| {
        let mut q = Vec::new();
        if let Some(s) = section {
            q.push(format!("s={s}"));
        }
        if let Some(r) = r {
            q.push(format!("r={}", url_encode(r)));
        }
        if q.is_empty() {
            "/".to_string()
        } else {
            format!("/?{}", q.join("&"))
        }
    };
    let mut chips = vec![ScopeChip {
        label: "all remotes".into(),
        href: link(None),
        class: if current.is_none() { "on" } else { "" },
    }];
    for r in &project.remotes {
        let mark = sync
            .iter()
            .find(|s| s.remote == r.name)
            .map_or_else(String::new, |s| sync_glyph(s.state));
        chips.push(ScopeChip {
            label: format!("{}{mark}", r.name),
            href: link(Some(&r.name)),
            class: if current == Some(r.name.as_str()) {
                "on"
            } else {
                ""
            },
        });
    }
    chips
}

/// ` ✔`, ` ↑2`, ` ↓1`, ` ⇄` or ` ∅`: where a remote stands against the branch.
pub fn sync_glyph(s: gitkraft_hub::project::SyncState) -> String {
    use gitkraft_hub::project::SyncState::{Ahead, Behind, Diverged, InSync, Missing};
    match s {
        InSync => " ✔".into(),
        Ahead(n) => format!(" ↑{n}"),
        Behind(n) => format!(" ↓{n}"),
        Diverged { .. } => " ⇄".into(),
        Missing => " ∅".into(),
    }
}

#[page("/")]
async fn dashboard(cx: &Cx) -> Result<impl View> {
    let params = query_params::<SectionParams>(cx)?;
    let session: &Session = app_context(cx);
    let dash = session.dashboard();
    let first = dash.visible().next().map(|(i, _)| i);
    let index = params
        .s
        .as_deref()
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|i| dash.sections.get(*i).is_some_and(|s| !s.hidden))
        .or(first);
    // `?r=codeberg` shows one forge; an unknown name shows everything
    let remote = params
        .r
        .as_deref()
        .filter(|r| session.project().select(r).is_ok_and(|v| v.len() == 1))
        .map(str::to_string);
    let scope = match remote
        .as_deref()
        .and_then(|r| session.project().select(r).ok())
    {
        Some(mut one) if one.len() == 1 => gitkraft_hub::project::Scope::Only(one.remove(0)),
        _ => gitkraft_hub::project::Scope::All,
    };
    let multi = session.project().is_multi();
    let chips = scope_chips(session, index, remote.as_deref());
    let (name, rows, errors) = match index {
        Some(i) => {
            let data = session.section_data(i).await.map(|mut d| {
                d.retain_scope(&scope);
                d
            });
            (
                dash.sections[i].name.clone(),
                data.as_ref().map(|d| rows_in(d, multi)).unwrap_or_default(),
                data.map(|d| d.errors().to_vec()).unwrap_or_default(),
            )
        }
        None => (
            "Dashboard".into(),
            Vec::new(),
            vec!["No sections: add some to dashboard.toml".to_string()],
        ),
    };
    let empty = rows.is_empty() && errors.is_empty();
    let count = rows.len();
    let active = index.map(|i| format!("s{i}")).unwrap_or_default();
    Ok(view! {
        shell(title: format!("{name} · GitKraft"), nav: nav(session, &active), vars: session.css_vars(), token: session.token().to_string(),
            <div class="head">
                <h1>(name.clone())</h1>
                <span class="count dim" id="gk-count">(format!("{count} items"))</span>
                <span class="grow"></span>
                <a class="btn" href="/new?kind=issue">"＋ New issue"</a>
                <a class="btn primary" href="/new?kind=pr">"＋ New pull request"</a>
            </div>
            <div class="scope">
                for c in chips { <a class=(c.class) href=(c.href)>(c.label)</a> }
            </div>
            if !empty { <input id="gk-filter" class="filter" type="search" placeholder="Filter this list…  ( / )" autocomplete="off" aria-label="Filter this list"> }
            for e in errors { <div class="note err">(e)</div> }
            if empty { <p class="dim">"Nothing here. Everything in this section is done, or the filters of its dashboard.toml entry match nothing."</p> }
            <table class="list" id="gk-list">
                for r in rows {
                    <tr class="item">
                        <td class="mark"><span class=(r.class)>(r.mark)</span></td>
                        <td>
                            <a class="title" href=(r.href)>(r.title)</a>
                            for (l, c) in r.labels { <span class="chip" style=(format!("--c:#{c}"))>(l)</span> }
                            for f in r.facts { <span class="fact">(f)</span> }
                            <div class="meta small">(r.meta)</div>
                        </td>
                    </tr>
                }
            </table>
        )
    })
}

#[derive(Debug)]
#[topcoat::router::query_params(error = redirect("/"))]
pub struct ItemParams {
    /// `host/owner/name`.
    pub repo: Option<String>,
    /// Number.
    pub n: Option<String>,
    /// PR tab.
    pub tab: Option<String>,
    /// Run id.
    pub id: Option<String>,
    /// Job id.
    pub job: Option<String>,
    /// Days.
    pub days: Option<String>,
    /// Wiki page slug.
    pub page: Option<String>,
}

fn parse_item(p: &ItemParams) -> Option<(RepoId, u64)> {
    Some((
        RepoId::from_key(p.repo.as_deref()?)?,
        p.n.as_deref()?.parse().ok()?,
    ))
}

/// A line of a diff with its CSS class.
pub fn diff_class(l: &str) -> &'static str {
    if l.starts_with("+++") || l.starts_with("---") || l.starts_with("diff ") {
        "ctx"
    } else if l.starts_with('+') {
        "add"
    } else if l.starts_with('-') {
        "del"
    } else if l.starts_with("@@") {
        "hunk"
    } else {
        "ctx"
    }
}

/// Lines of the diff shown at most (the rest is cut with a note).
const DIFF_LINES: usize = 4000;

fn act_json(v: serde_json::Value) -> String {
    v.to_string()
}

#[page("/pr")]
async fn pull_request(cx: &Cx) -> Result<impl View> {
    let params = query_params::<ItemParams>(cx)?;
    let session: &Session = app_context(cx);
    let (repo, number) = parse_item(params).ok_or_else(not_found)?;
    let detail = session
        .hub()
        .pr_detail(&repo, number)
        .await
        .map_err(|_| not_found())?;
    let tab = params.tab.clone().unwrap_or_else(|| "overview".into());
    let pr = detail.pr.clone();
    let key = repo.key();
    let base = format!("/pr?repo={}&n={number}", url_encode(&key));
    let state_word = match (pr.state, pr.draft) {
        (ItemState::Open, true) => "draft",
        (ItemState::Open, false) => "open",
        (ItemState::Merged, _) => "merged",
        (ItemState::Closed, _) => "closed",
    };
    let checks = match pr.checks {
        Some(ChecksState::Success) => "✔ checks passed",
        Some(ChecksState::Failure) => "✘ checks failed",
        Some(ChecksState::Pending) => "● checks running",
        None => "",
    };
    // The latest verdict of each reviewer, in the order they first appeared.
    let mut reviews: Vec<(String, &'static str)> = Vec::new();
    for r in &detail.reviews {
        let (what, class) = match r.verdict {
            Some(ReviewVerdict::Approve) => ("approved", "ok"),
            Some(ReviewVerdict::RequestChanges) => ("requested changes", "err"),
            _ => ("commented", "mu"),
        };
        let text = format!("{} {what}", r.author.login);
        match reviews
            .iter_mut()
            .find(|(t, _)| t.split(' ').next() == Some(r.author.login.as_str()))
        {
            // a plain comment never replaces an approval or a request for changes
            Some(slot) if class == "mu" => {
                let _ = slot;
            }
            Some(slot) => *slot = (text, class),
            None => reviews.push((text, class)),
        }
    }
    let (verdict, verdict_class) = if pr.mergeable == Some(false) {
        ("⚠ Conflicts must be resolved before merging", "err")
    } else if pr.checks == Some(ChecksState::Failure) {
        ("✘ Some checks failed", "err")
    } else if reviews.iter().any(|(_, c)| *c == "err") {
        ("✘ Changes were requested", "err")
    } else if pr.checks == Some(ChecksState::Pending) {
        ("● Checks are still running", "warn")
    } else if pr.behind == Some(true) {
        ("↓ Behind the target branch: update it first", "warn")
    } else if pr.draft {
        ("◌ Draft: mark it ready first", "mu")
    } else {
        ("✔ Ready to merge", "ok")
    };
    let files = detail
        .diff
        .lines()
        .filter(|l| l.starts_with("diff --git "))
        .count();
    // The conversations of the forge, then the diff with each under its line. A forge that cannot
    // list them leaves the diff as it was, with a note.
    let (threads, thread_note) = match session.hub().backend(&repo.host) {
        Some(b) => match b.review_threads(&repo, number).await {
            Ok(t) => (t, None),
            Err(e) => (
                Vec::new(),
                Some(format!("Conversations on lines could not be loaded: {e}")),
            ),
        },
        None => (Vec::new(), None),
    };
    let laid = crate::review::diff_html(&detail.diff, &threads, DIFF_LINES, &ago);
    let cut = detail.diff.lines().count() > DIFF_LINES;
    let open_threads = threads.iter().filter(|t| !t.resolved).count();
    let loose_html: String = laid
        .loose
        .iter()
        .map(|&i| crate::review::thread_html(&threads[i], i, &ago, true))
        .collect();
    let all_threads_html: String = threads
        .iter()
        .enumerate()
        .map(|(i, t)| crate::review::thread_html(t, i, &ago, true))
        .collect();
    let diff_html = format!(
        "{}<div class=\"files\" data-repo=\"{}\" data-n=\"{number}\">{}{}</div>",
        if loose_html.is_empty() {
            String::new()
        } else {
            format!("<h2>Conversations not on a visible line</h2>{loose_html}")
        },
        crate::render::esc(&key),
        laid.html,
        if cut {
            format!(
                "<div class=\"note warn\">Diff cut after {DIFF_LINES} lines: open it on the forge for the rest.</div>"
            )
        } else {
            String::new()
        }
    );
    let images = gitkraft_hub::markdown::image_urls(&format!(
        "{}\n{}",
        pr.body,
        detail
            .comments
            .iter()
            .map(|c| c.body.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    ));
    let open = pr.state == ItemState::Open;
    let target = serde_json::json!({ "repo": key, "number": number });
    let with = |extra: serde_json::Value| {
        let mut v = target.clone();
        if let (Some(o), Some(e)) = (v.as_object_mut(), extra.as_object()) {
            o.extend(e.clone());
        }
        act_json(v)
    };
    let approve = with(serde_json::json!({"action": "review", "verdict": "approve"}));
    let changes = with(serde_json::json!({"action": "review", "verdict": "request_changes"}));
    let comment = with(serde_json::json!({"action": "comment", "kind": "pr"}));
    let merge = with(serde_json::json!({"action": "merge", "method": "merge"}));
    let squash = with(serde_json::json!({"action": "merge", "method": "squash"}));
    let with_method = |when: &str, force: bool| {
        with(serde_json::json!({"action": "merge", "when": when, "force": force}))
    };
    let when_green = with_method("when_green", false);
    let queue = with_method("queue", false);
    let force = with_method("now", true);
    let update = with(serde_json::json!({"action": "update_branch"}));
    let cancel_auto = with(serde_json::json!({"action": "cancel_auto_merge"}));
    let worktree = with(serde_json::json!({"action": "worktree"}));
    let toggle = with(serde_json::json!({"action": "set_open", "kind": "pr", "open": !open}));
    let toggle_label = if open { "Close" } else { "Reopen" };
    let edit_labels = with(serde_json::json!({"action": "labels", "kind": "pr"}));
    let ai_summary = with(serde_json::json!({"action": "pr_ai", "what": "summary"}));
    let ai_catch_up = with(serde_json::json!({"action": "pr_ai", "what": "catch_up"}));
    let ai_review = with(serde_json::json!({"action": "pr_ai", "what": "review"}));
    Ok(view! {
        shell(title: format!("{} · #{number}", pr.title), nav: nav(session, ""), vars: session.css_vars(), token: session.token().to_string(),
            <h1>(pr.title.clone())</h1>
            <div class="meta">
                <span class=(format!("badge {state_word}"))>(state_word)</span>
                " "(format!("{}#{number} by {} · {} → {}", repo.full_name(), pr.author.login, pr.source_branch, pr.target_branch))
                " "<span>(checks)</span>
                if pr.mergeable == Some(false) { " "<span class="err">"⚠ conflicts"</span> }
                else if pr.behind == Some(true) { " "<span class="warn">"↓ behind target · update branch"</span> }
                if let (Some(a), Some(d)) = (pr.additions, pr.deletions) { " "<span class="mu">(format!("+{a} −{d}"))</span> }
            </div>
            if !pr.labels.is_empty() { <div class="labels">for (l, c) in label_chips(&pr.labels) { <span class="chip" style=(format!("--c:#{c}"))>(l)</span> }</div> }
            for e in detail.errors.clone() { <div class="note warn">(e)</div> }
            if open {
                <div class="panel mergebox">
                    <span class=(format!("why {verdict_class}"))>(verdict)</span>
                    <select id="mm" title="How the commits are combined">
                        <option value="merge">"merge commit"</option>
                        <option value="squash">"squash"</option>
                        <option value="rebase">"rebase"</option>
                    </select>
                    <button class="primary" data-act=(merge) data-method="mm" data-confirm="Merge this pull request?" onclick="actBtn(this)">"Merge"</button>
                    <button data-act=(squash) data-confirm="Squash and merge?" onclick="actBtn(this)">"Squash"</button>
                    <button data-act=(when_green) data-method="mm" data-confirm="Merge when the checks pass?" onclick="actBtn(this)">"When green"</button>
                </div>
            }
            <div class="bar">
                <button class="primary" data-act=(approve) data-from="note" onclick="actBtn(this)">"Approve"</button>
                <button data-act=(changes) data-from="note" onclick="actBtn(this)">"Request changes"</button>
                if gitkraft_hub::browser::is_web_url(&pr.url) { <a class="btn" href=(pr.url.clone()) target="_blank" rel="noopener noreferrer" title="Open this pull request on the forge">"Open in browser ↗"</a> }
                <button data-act=(worktree) title="Fetch this pull request into a worktree next to your local checkout" onclick="actBtn(this)">"Check out"</button>
                <details class="more">
                    <summary>"More ▾"</summary>
                    <div class="pop">
                        if open {
                            <button data-act=(queue) data-method="mm" data-confirm="Add to the merge queue?" onclick="actBtn(this)">"Queue"</button>
                            <button data-act=(update) data-confirm="Update this branch with its target branch?" onclick="actBtn(this)">"Update branch"</button>
                            <button data-act=(cancel_auto) data-confirm="Cancel the scheduled merge or leave the merge queue?" onclick="actBtn(this)">"Cancel auto-merge"</button>
                            <button class="danger" data-act=(force) data-method="mm" data-confirm="FORCE merge past branch rules? This needs admin rights and skips required checks and reviews." onclick="actBtn(this)">"Force merge"</button>
                        }
                        <button data-act=(ai_summary) data-show="ai" title="AI summary of this pull request (a draft; the host must allow it with `gitkraft-tui ai-allow`)" onclick="actBtn(this)">"Summarize"</button>
                        <button data-act=(ai_catch_up) data-show="ai" data-since="1" title="AI catch-up on the thread (a draft)" onclick="actBtn(this)">"Catch up"</button>
                        <button data-act=(ai_review) data-show="ai" data-into="note" title="AI review notes to edit and send yourself (a draft)" onclick="actBtn(this)">"Review draft"</button>
                        <button data-act=(edit_labels) data-ask="Labels to change, like +bug -wontfix" data-field="text" onclick="actBtn(this)">"Labels"</button>
                    </div>
                </details>
                <span class="grow"></span>
                <button class="danger" data-act=(toggle) data-confirm=(format!("{toggle_label} this pull request?")) onclick="actBtn(this)">(toggle_label)</button>
            </div>
            <pre id="ai" class="panel" hidden="hidden"></pre>
            <nav class="tabs">
                <a href=(format!("{base}&tab=overview")) class=(if tab != "diff" { "on" } else { "" })>(format!("Conversation {}", detail.comments.len()))</a>
                <a href=(format!("{base}&tab=diff")) class=(if tab == "diff" { "on" } else { "" })>(if open_threads > 0 { format!("Diff {files} · 💬 {open_threads}") } else { format!("Diff {files}") })</a>
            </nav>
            for n in thread_note.iter() { <div class="note warn">(n)</div> }
            if tab == "diff" {
                <div class="meta small">"Hover a line and press + to comment on it. Add to a review to send everything together, with a verdict."</div>
                (Unescaped::new_unchecked(diff_html))
            } else {
                if !reviews.is_empty() { <div class="reviews">for (r, class) in reviews { <span class=(format!("review {class}"))>(r)</span> }</div> }
                <div class="panel md">(Unescaped::new_unchecked(if pr.body.trim().is_empty() { "<p class=\"dim\">No description.</p>".to_string() } else { crate::markdown::to_html(&pr.body) }))</div>
                for url in images { <img class="shot" loading="lazy" referrerpolicy="no-referrer" src=(url)> }
                for c in detail.comments.clone() {
                    <div class="comment"><b>(c.author.login.clone())</b>" "<span class="meta small">(ago(c.created_at))</span><div class="md">(Unescaped::new_unchecked(crate::markdown::to_html(&c.body)))</div></div>
                }
                if !threads.is_empty() {
                    <h2>(format!("Code conversations · {open_threads} open of {}", threads.len()))</h2>
                    (Unescaped::new_unchecked(all_threads_html))
                }
                <h2>"Write a comment or a review note"</h2>
                <textarea id="note" placeholder="Comment, or the note for a review (optional for approving, required for requesting changes)"></textarea>
                <div class="bar"><button class="primary" data-act=(comment) data-from="note" onclick="actBtn(this)">"Comment"</button></div>
            }
        )
    })
}

/// The branch the first checkout is on and the branch a pull request most likely goes into.
fn branch_guess(session: &Session) -> (String, String) {
    session.repos().first().map_or_else(
        || (String::new(), "main".into()),
        |dir| gitkraft_hub::project::branch_guess(dir),
    )
}

/// The repositories a new issue or pull request can go to: the checkout's remotes, then the
/// ones the dashboard names.
fn target_repos(session: &Session) -> Vec<String> {
    let mut repos: Vec<String> = session.project().repos().iter().map(RepoId::key).collect();
    for s in &session.dashboard().sections {
        for r in &s.repos {
            if !repos.contains(r) && RepoId::from_key(r).is_some() {
                repos.push(r.clone());
            }
        }
    }
    repos
}

#[derive(Debug)]
#[topcoat::router::query_params(error = redirect("/"))]
pub struct NewParams {
    /// `issue` or `pr`.
    pub kind: Option<String>,
    /// `host/owner/name`.
    pub repo: Option<String>,
}

/// The form that opens an issue or a pull request.
#[page("/new")]
async fn new_item(cx: &Cx) -> Result<impl View> {
    let params = query_params::<NewParams>(cx)?;
    let session: &Session = app_context(cx);
    let is_pr = params.kind.as_deref() == Some("pr");
    let repos = target_repos(session);
    let chosen = params
        .repo
        .clone()
        .filter(|r| RepoId::from_key(r).is_some())
        .or_else(|| repos.first().cloned())
        .unwrap_or_default();
    let (head, base) = branch_guess(session);
    let kind = if is_pr { "pr" } else { "issue" };
    let heading = if is_pr {
        "New pull request"
    } else {
        "New issue"
    };
    Ok(view! {
        shell(title: format!("{heading} · GitKraft"), nav: nav(session, ""), vars: session.css_vars(), token: session.token().to_string(),
            <div class="head">
                <h1>(heading)</h1>
                <span class="grow"></span>
                <a class="btn" href=(if is_pr { "/new?kind=issue" } else { "/new?kind=pr" })>(if is_pr { "Open an issue instead" } else { "Open a pull request instead" })</a>
            </div>
            if repos.is_empty() { <div class="note warn">"No repository known: start gitkraft-web inside a checkout, or name repositories in dashboard.toml. You can still type one below."</div> }
            <form class="form" onsubmit="return gkCreate(this)" data-kind=(kind)>
                <label>"Repository (host/owner/name)"
                    <input type="text" name="repo" list="gk-repos" value=(chosen) required="required" autocomplete="off" placeholder="github.com/owner/name">
                </label>
                <datalist id="gk-repos">for r in repos { <option value=(r)></option> }</datalist>
                if is_pr {
                    <div class="row2">
                        <label>"From branch"<input type="text" name="head" value=(head) required="required" placeholder="feature/my-change"></label>
                        <label>"Into branch"<input type="text" name="base" value=(base) required="required" placeholder="main"></label>
                    </div>
                }
                <label>"Title"<input type="text" name="title" required="required" autofocus="autofocus" placeholder="A short summary"></label>
                <label>"Description (Markdown)"<textarea name="body" placeholder="What and why. Link issues with #123."></textarea></label>
                if is_pr {
                    <label><span><input type="checkbox" name="draft"> " Open as a draft"</span></label>
                } else {
                    <label>"Labels (space separated, optional)"<input type="text" name="labels" placeholder="bug docs"></label>
                }
                <div class="bar"><button class="primary" type="submit">(if is_pr { "Create pull request" } else { "Create issue" })</button><a class="btn" href="/">"Cancel"</a></div>
            </form>
        )
    })
}

#[page("/issue")]
async fn issue(cx: &Cx) -> Result<impl View> {
    let params = query_params::<ItemParams>(cx)?;
    let session: &Session = app_context(cx);
    let (repo, number) = parse_item(params).ok_or_else(not_found)?;
    let backend = session.hub().backend(&repo.host).ok_or_else(not_found)?;
    let issue = backend
        .issue(&repo, number)
        .await
        .map_err(|_| not_found())?;
    let comments = backend
        .comments(&repo, gitkraft_platforms::ItemKind::Issue, number)
        .await
        .unwrap_or_default();
    let open = issue.state == ItemState::Open;
    let key = repo.key();
    let comment = act_json(
        serde_json::json!({"action": "comment", "repo": key, "number": number, "kind": "issue"}),
    );
    let toggle = act_json(
        serde_json::json!({"action": "set_open", "repo": key, "number": number, "kind": "issue", "open": !open}),
    );
    let edit_labels = act_json(
        serde_json::json!({"action": "labels", "repo": key, "number": number, "kind": "issue"}),
    );
    let images = gitkraft_hub::markdown::image_urls(&format!(
        "{}\n{}",
        issue.body,
        comments
            .iter()
            .map(|c| c.body.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    ));
    Ok(view! {
        shell(title: format!("{} · #{number}", issue.title), nav: nav(session, ""), vars: session.css_vars(), token: session.token().to_string(),
            <h1>(issue.title.clone())</h1>
            <div class="meta">
                <span class=(if open { "badge open" } else { "badge closed" })>(if open { "open" } else { "closed" })</span>
                " "(format!("{}#{number} by {}", repo.full_name(), issue.author.login))
            </div>
            if !issue.labels.is_empty() { <div class="labels">for (l, c) in label_chips(&issue.labels) { <span class="chip" style=(format!("--c:#{c}"))>(l)</span> }</div> }
            <div class="panel md">(Unescaped::new_unchecked(if issue.body.trim().is_empty() { "<p class=\"dim\">No description.</p>".to_string() } else { crate::markdown::to_html(&issue.body) }))</div>
            for url in images { <img class="shot" loading="lazy" referrerpolicy="no-referrer" src=(url)> }
            for c in comments { <div class="comment"><b>(c.author.login.clone())</b>" "<span class="meta small">(ago(c.created_at))</span><div class="md">(Unescaped::new_unchecked(crate::markdown::to_html(&c.body)))</div></div> }
            <textarea id="note" placeholder="Write a comment"></textarea>
            <div class="bar">
                if gitkraft_hub::browser::is_web_url(&issue.url) { <a class="btn" href=(issue.url.clone()) target="_blank" rel="noopener noreferrer" title="Open this issue on the forge">"Open in browser ↗"</a> }
                <button class="primary" data-act=(comment) data-from="note" onclick="actBtn(this)">"Comment"</button>
                <button data-act=(edit_labels) data-ask="Labels to change, like +bug -wontfix" data-field="text" onclick="actBtn(this)">"Labels"</button>
                <button class="danger" data-act=(toggle) data-confirm="Change the state of this issue?" onclick="actBtn(this)">(if open { "Close" } else { "Reopen" })</button>
            </div>
        )
    })
}

fn parse_run(p: &ItemParams) -> Option<(RepoId, u64)> {
    Some((
        RepoId::from_key(p.repo.as_deref()?)?,
        p.id.as_deref()?.parse().ok()?,
    ))
}

#[page("/ci/run")]
async fn ci_run(cx: &Cx) -> Result<impl View> {
    let params = query_params::<ItemParams>(cx)?;
    let session: &Session = app_context(cx);
    let (repo, id) = parse_run(params).ok_or_else(not_found)?;
    let ci = session.hub().ci(&repo.host).ok_or_else(not_found)?;
    let detail = ci.run_detail(&repo, id).await.map_err(|_| not_found())?;
    let run = detail.run.clone();
    let key = repo.key();
    let (mark, class) = run_mark(run.status);
    let timeline = Unescaped::new_unchecked(render::gantt_svg(&gantt(&detail)));
    let jobs: Vec<(String, &'static str, &'static str, String, String)> = detail
        .jobs
        .iter()
        .map(|j| {
            let (m, c) = run_mark(j.status);
            (
                format!("/ci/log?repo={}&job={}&id={id}", url_encode(&key), j.id),
                m,
                c,
                format!(
                    "{}{}",
                    j.stage
                        .as_deref()
                        .map(|s| format!("{s} · "))
                        .unwrap_or_default(),
                    j.name
                ),
                job_seconds(j).map(format_seconds).unwrap_or_default(),
            )
        })
        .collect();
    let rerun_failed = act_json(
        serde_json::json!({"action": "rerun", "repo": key, "run_id": id, "branch": run.branch, "scope": "failed"}),
    );
    let rerun_all = act_json(
        serde_json::json!({"action": "rerun", "repo": key, "run_id": id, "branch": run.branch, "scope": "all"}),
    );
    let cancel = act_json(serde_json::json!({"action": "cancel", "repo": key, "run_id": id}));
    let active = run.status.is_active();
    let failed = detail.jobs.iter().any(|j| j.status == Status::Failed);
    let explain = act_json(serde_json::json!({"action": "explain", "repo": key, "run_id": id}));
    let dispatch_href = format!("/ci/dispatch?repo={}", url_encode(&key));
    // Platforms without artifacts (Woodpecker) answer with an error: the section is just absent.
    let artifacts: Vec<(String, String, String)> = ci
        .artifacts(&repo, id)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|a| !a.expired)
        .map(|a| {
            (
                format!(
                    "/ci/artifact?repo={}&id={}&job={}",
                    url_encode(&key),
                    id,
                    a.id
                ),
                a.name,
                format_bytes(a.size),
            )
        })
        .collect();
    Ok(view! {
        shell(title: format!("{} #{}", run.name, run.number), nav: nav(session, ""), vars: session.css_vars(), token: session.token().to_string(),
            <h1><span class=(class)>(mark)</span>" "(format!("{} #{}", run.name, run.number))</h1>
            <div class="meta">(format!("{} · {} · {} · {}", repo.full_name(), run.branch, run.event, run.actor))</div>
            <div class="meta small">(run.title.clone())</div>
            <div class="bar">
                if gitkraft_hub::browser::is_web_url(&run.url) { <a class="btn" href=(run.url.clone()) target="_blank" rel="noopener noreferrer" title="Open this run on the forge">"Open in browser ↗"</a> }
                <button data-act=(rerun_failed) data-confirm="Re-run the failed jobs?" onclick="actBtn(this)">"Re-run failed"</button>
                <button data-act=(rerun_all) data-confirm="Re-run every job?" onclick="actBtn(this)">"Re-run all"</button>
                if active { <button class="danger" data-act=(cancel) data-confirm="Cancel this run?" onclick="actBtn(this)">"Cancel"</button> }
                if failed { <button data-act=(explain) data-show="ai" title="Ask the AI why it failed (a draft)" onclick="actBtn(this)">"Explain failure"</button> }
                <a class="btn" href=(dispatch_href)>"Run a workflow…"</a>
                if active { <meta http-equiv="refresh" content="10"> }
            </div>
            <pre id="ai" class="panel" hidden="hidden"></pre>
            <h2>"Timeline"</h2>
            <div class="panel">(timeline)</div>
            if !artifacts.is_empty() {
                <h2>"Artifacts"</h2>
                <table>
                    for (href, name, size) in artifacts {
                        <tr><td><a href=(href)>(name)</a></td><td class="meta">(size)</td></tr>
                    }
                </table>
            }
            <h2>"Jobs"</h2>
            <table>
                for (href, m, c, name, secs) in jobs {
                    <tr><td class="mark"><span class=(c)>(m)</span></td><td><a href=(href)>(name)</a></td><td class="meta">(secs)</td></tr>
                }
            </table>
        )
    })
}

/// `12.3 MB`.
fn format_bytes(n: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

/// The form that starts a workflow by hand.
#[page("/ci/dispatch")]
async fn ci_dispatch(cx: &Cx) -> Result<impl View> {
    let params = query_params::<ItemParams>(cx)?;
    let session: &Session = app_context(cx);
    let repo =
        RepoId::from_key(params.repo.as_deref().unwrap_or_default()).ok_or_else(not_found)?;
    let ci = session.hub().ci(&repo.host).ok_or_else(not_found)?;
    let workflows: Vec<(String, String)> = ci
        .list_workflows(&repo)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|w| w.active)
        .map(|w| (w.file, w.name))
        .collect();
    let key = repo.key();
    let back = format!("/ci/dispatch?repo={}", url_encode(&key));
    Ok(view! {
        shell(title: format!("Run a workflow · {}", repo.full_name()), nav: nav(session, ""), vars: session.css_vars(), token: session.token().to_string(),
            <h1>"Run a workflow"</h1>
            <div class="meta">(repo.full_name())" · "<a href=(back)>"reload"</a></div>
            <div class="panel">
                <input type="hidden" id="d-repo" value=(key)>
                if workflows.is_empty() {
                    <div class="meta">"No workflow files: this platform starts a pipeline on a branch."</div>
                } else {
                    <label>"Workflow "
                        <select id="d-workflow">
                            for (file, name) in workflows { <option value=(file.clone())>(format!("{name} ({file})"))</option> }
                        </select>
                    </label>
                }
                <label>"Branch or tag "<input id="d-ref" value="main"></label>
                <label>"Inputs (key=value, one per line)"<textarea id="d-inputs" rows="4"></textarea></label>
                <button class="primary" onclick="gkDispatch()">"Start"</button>
            </div>
        )
    })
}

/// Downloads an artifact zip of a run.
#[route(GET "/ci/artifact")]
async fn ci_artifact(cx: &Cx) -> Result<ZipDownload> {
    let params = query_params::<ItemParams>(cx)?;
    let session: &Session = app_context(cx);
    let repo =
        RepoId::from_key(params.repo.as_deref().unwrap_or_default()).ok_or_else(not_found)?;
    let run: u64 = params
        .id
        .as_deref()
        .and_then(|j| j.parse().ok())
        .ok_or_else(not_found)?;
    let artifact: u64 = params
        .job
        .as_deref()
        .and_then(|j| j.parse().ok())
        .ok_or_else(not_found)?;
    let ci = session.hub().ci(&repo.host).ok_or_else(not_found)?;
    let name = ci
        .artifacts(&repo, run)
        .await
        .map_err(|_| not_found())?
        .into_iter()
        .find(|a| a.id == artifact)
        .map(|a| a.name)
        .ok_or_else(not_found)?;
    let bytes = ci
        .download_artifact(&repo, artifact)
        .await
        .map_err(|_| not_found())?;
    Ok(ZipDownload {
        file: format!("{run}-{}.zip", gitkraft_hub::artifacts::safe_name(&name)),
        bytes,
    })
}

/// A zip sent as a download.
#[derive(Debug)]
struct ZipDownload {
    file: String,
    bytes: Vec<u8>,
}

impl IntoResponse for ZipDownload {
    fn into_response(self, _cx: &Cx) -> Result<Response> {
        Ok(Response::builder()
            .header("Content-Type", "application/zip")
            .header(
                "Content-Disposition",
                format!("attachment; filename=\"{}\"", self.file),
            )
            .body(Body::from(self.bytes))?)
    }
}

#[page("/ci/log")]
async fn ci_log(cx: &Cx) -> Result<impl View> {
    let params = query_params::<ItemParams>(cx)?;
    let session: &Session = app_context(cx);
    let repo =
        RepoId::from_key(params.repo.as_deref().unwrap_or_default()).ok_or_else(not_found)?;
    let job: u64 = params
        .job
        .as_deref()
        .and_then(|j| j.parse().ok())
        .ok_or_else(not_found)?;
    let ci = session.hub().ci(&repo.host).ok_or_else(not_found)?;
    let raw = ci.job_log(&repo, job).await.map_err(|_| not_found())?;
    let lines = parse_log(&raw);
    let found: Vec<(String, String, &'static str)> = extract(&lines)
        .into_iter()
        .map(|a| {
            let at = match (&a.file, a.line) {
                (Some(f), Some(l)) => format!("{f}:{l}"),
                (Some(f), None) => f.clone(),
                _ => String::new(),
            };
            (
                format!("#L{}", lines[a.log_index].number),
                format!("{at} {}", a.message),
                if a.severity == Severity::Error {
                    "err"
                } else {
                    "warn"
                },
            )
        })
        .collect();
    let explain = act_json(serde_json::json!({
        "action": "explain",
        "repo": repo.key(),
        "run_id": params.id.as_deref().and_then(|i| i.parse::<u64>().ok()).unwrap_or(0),
        "job_id": job,
    }));
    let back = params
        .id
        .as_deref()
        .map(|id| format!("/ci/run?repo={}&id={id}", url_encode(&repo.key())))
        .unwrap_or_else(|| "/".into());
    let body = Unescaped::new_unchecked(render::log_html(&lines));
    Ok(view! {
        shell(title: format!("Log · job {job}"), nav: nav(session, ""), vars: session.css_vars(), token: session.token().to_string(),
            <h1>(format!("Log of job {job}"))</h1>
            <div class="meta"><a href=(back)>"← back to the run"</a>" · "(format!("{} lines", lines.len()))</div>
            <div class="bar"><button data-act=(explain) data-show="ai" title="Ask the AI about this job (a draft)" onclick="actBtn(this)">"Explain failure"</button>
                <input id="logq" type="search" placeholder="Search the log" aria-label="Search the log" oninput="gkLogFind(0)" onkeydown="if(event.key==='Enter'){event.preventDefault();gkLogFind(event.shiftKey?-1:1)}">
                <button title="Previous match" onclick="gkLogFind(-1)">"↑"</button><button title="Next match" onclick="gkLogFind(1)">"↓"</button><span id="logn" class="meta"></span></div>
            <pre id="ai" class="panel" hidden="hidden"></pre>
            if !found.is_empty() {
                <h2>(format!("{} problems found", found.len()))</h2>
                <div class="panel">
                    for (href, text, class) in found { <div><a href=(href) class=(class)>(text)</a></div> }
                </div>
            }
            (body)
        )
    })
}

#[page("/pulse")]
async fn pulse(cx: &Cx) -> Result<impl View> {
    let params = query_params::<ItemParams>(cx)?;
    let session: &Session = app_context(cx);
    let days: u32 = params
        .days
        .as_deref()
        .and_then(|d| d.parse().ok())
        .filter(|d| (1..=365).contains(d))
        .unwrap_or(30);
    let dash = session.dashboard();
    let mut repos: Vec<String> = dash
        .sections
        .iter()
        .flat_map(|s| s.repos.iter().cloned())
        .collect();
    repos.sort();
    repos.dedup();
    let chosen = params
        .repo
        .clone()
        .filter(|r| RepoId::from_key(r).is_some())
        .or_else(|| repos.first().cloned());
    let contributions = session.hub().contributions().await;
    let today = Utc::now().date_naive();
    let heat = Unescaped::new_unchecked(render::heatmap_svg(&contributions.items, today));
    let total = render::year_total(&contributions.items, today);
    let data = match chosen.as_deref().and_then(RepoId::from_key) {
        Some(repo) => Some(session.hub().repo_pulse(&repo, days).await),
        None => None,
    };
    let bars = data
        .as_ref()
        .map(|p| Unescaped::new_unchecked(render::bars_svg(&p.prs_per_day, "PRs opened")));
    let stats: Vec<(String, usize)> = data
        .as_ref()
        .map(|p| {
            vec![
                ("PRs opened".to_string(), p.prs_opened),
                ("PRs merged".into(), p.prs_merged),
                ("PRs closed".into(), p.prs_closed),
                ("PRs open now".into(), p.prs_open_now),
                ("Issues opened".into(), p.issues_opened),
                ("Issues closed".into(), p.issues_closed),
                ("CI green".into(), p.ci_green),
                ("CI red".into(), p.ci_red),
            ]
        })
        .unwrap_or_default();
    let authors: Vec<String> = data
        .as_ref()
        .map(|p| {
            p.top_authors
                .iter()
                .map(|(a, n)| format!("{a} · {n}"))
                .collect()
        })
        .unwrap_or_default();
    let errors = contributions.errors.clone();
    let range_links: Vec<(String, String, bool)> = [7u32, 30, 90, 365]
        .iter()
        .map(|d| {
            (
                format!(
                    "/pulse?repo={}&days={d}",
                    url_encode(chosen.as_deref().unwrap_or_default())
                ),
                format!("{d} days"),
                *d == days,
            )
        })
        .collect();
    let repo_links: Vec<(String, String, bool)> = repos
        .iter()
        .map(|r| {
            (
                format!("/pulse?repo={}&days={days}", url_encode(r)),
                r.clone(),
                Some(r) == chosen.as_ref(),
            )
        })
        .collect();
    Ok(view! {
        shell(title: "Pulse · GitKraft".to_string(), nav: nav(session, "pulse"), vars: session.css_vars(), token: session.token().to_string(),
            <h1>"Contributions"</h1>
            <div class="meta">(format!("{total} contributions in the last year, all accounts"))</div>
            for e in errors { <div class="note warn">(e)</div> }
            <div class="panel">(heat)</div>
            <div class="meta small dim">"Click a day (or move with the arrow keys and press Enter) to see what you did."</div>
            <div id="day" class="panel" hidden="hidden"></div>
            <h1>"Pulse"</h1>
            <nav class="tabs">for (href, label, on) in repo_links { <a href=(href) class=(if on { "on" } else { "" })>(label)</a> }</nav>
            <nav class="tabs">for (href, label, on) in range_links { <a href=(href) class=(if on { "on" } else { "" })>(label)</a> }</nav>
            if data.is_none() { <p class="dim">"Add repos to your dashboard sections to see their pulse."</p> }
            <div class="grid">for (label, n) in stats { <div class="stat"><b>(n.to_string())</b>(label)</div> }</div>
            if let Some(b) = bars { <h2>"PRs opened per day"</h2><div class="panel">(b)</div> }
            if !authors.is_empty() { <h2>"Most active authors"</h2><div class="panel">for a in authors { <div>(a)</div> }</div> }
        )
    })
}

/// Discussions and wikis of one repository.
#[page("/community")]
async fn community(cx: &Cx) -> Result<impl View> {
    let params = query_params::<ItemParams>(cx)?;
    let session: &Session = app_context(cx);
    let dash = session.dashboard();
    let mut repos: Vec<String> = dash
        .sections
        .iter()
        .flat_map(|s| s.repos.iter().cloned())
        .collect();
    repos.sort();
    repos.dedup();
    let chosen = params
        .repo
        .clone()
        .filter(|r| RepoId::from_key(r).is_some())
        .or_else(|| repos.first().cloned());
    use gitkraft_hub::community::{self, Item, Tab};
    let repo = chosen.as_deref().and_then(RepoId::from_key);
    let tab = match params.tab.as_deref() {
        Some("wiki") => Tab::Wiki,
        Some("boards") => Tab::Board,
        _ => Tab::Discussions,
    };
    let key = chosen.clone().unwrap_or_default();
    let repo_links: Vec<(String, String, bool)> = repos
        .iter()
        .map(|r| {
            (
                format!("/community?repo={}&tab={}", url_encode(r), tab.label()),
                r.clone(),
                Some(r) == chosen.as_ref(),
            )
        })
        .collect();
    let tab_links: Vec<(String, String, bool)> = [
        (Tab::Discussions, "Discussions"),
        (Tab::Wiki, "Wiki"),
        (Tab::Board, "Boards"),
    ]
    .iter()
    .map(|(t, label)| {
        (
            format!("/community?repo={}&tab={}", url_encode(&key), t.label()),
            label.to_string(),
            *t == tab,
        )
    })
    .collect();
    // what the platform says is shown as a note: GitHub has no wiki API, the others have no discussions
    let mut note: Option<String> = None;
    let mut list: Vec<(String, String, String, String, String, String)> = Vec::new();
    let mut heading = String::new();
    let mut text: Option<String> = None;
    let mut comments: Vec<(String, String, String, String, bool, String)> = Vec::new();
    let mut act = String::new();
    let mut wiki_save = String::new();
    if let Some(repo) = &repo {
        // wiki pages are named by `page`, discussions and cards by `n`
        let open = match tab {
            Tab::Wiki => params.page.clone(),
            _ => params.n.clone(),
        };
        match open {
            Some(k) => {
                let item = Item {
                    key: k.clone(),
                    title: k.clone(),
                    ..Item::default()
                };
                match community::page(session.hub(), repo, tab, &item).await {
                    Ok(p) => {
                        heading = p.title.clone();
                        text = Some(p.text);
                        let number = k.parse::<u64>().unwrap_or(0);
                        comments = p
                            .comments
                            .into_iter()
                            .map(|c| {
                                let reply = if tab == Tab::Discussions {
                                    act_json(
                                        serde_json::json!({"action": "discussion_reply", "repo": key, "number": number, "comment_id": c.id}),
                                    )
                                } else {
                                    String::new()
                                };
                                let answer = if tab == Tab::Discussions && !c.reply {
                                    act_json(
                                        serde_json::json!({"action": "discussion_answer", "repo": key, "number": number, "comment_id": c.id}),
                                    )
                                } else {
                                    String::new()
                                };
                                (c.author, String::new(), c.body, reply, c.reply, answer)
                            })
                            .collect();
                        if tab == Tab::Wiki {
                            wiki_save = act_json(
                                serde_json::json!({"action": "wiki_save", "repo": key, "slug": k, "title": p.title}),
                            );
                        }
                        if tab == Tab::Discussions {
                            act = act_json(
                                serde_json::json!({"action": "discussion_comment", "repo": key, "number": k.parse::<u64>().unwrap_or(0)}),
                            );
                        }
                    }
                    Err(e) => note = Some(e),
                }
            }
            None => match community::list(session.hub(), repo, tab).await {
                Ok(items) => {
                    list = items
                        .into_iter()
                        .map(|i| {
                            let href = if i.key.is_empty() {
                                String::new()
                            } else {
                                format!(
                                    "/community?repo={}&tab={}&{}={}",
                                    url_encode(&key),
                                    tab.label(),
                                    if tab == Tab::Wiki { "page" } else { "n" },
                                    url_encode(&i.key)
                                )
                            };
                            let card = |action: &str, way: Option<&str>| {
                                if tab == Tab::Board && !i.key.is_empty() {
                                    act_json(
                                        serde_json::json!({"action": action, "repo": key, "number": i.key.parse::<u64>().unwrap_or(0), "board": i.board, "way": way}),
                                    )
                                } else {
                                    String::new()
                                }
                            };
                            let (mv, up, down) = (
                                card("move_card", None),
                                card("shift_card", Some("up")),
                                card("shift_card", Some("down")),
                            );
                            (href, i.title, i.meta, mv, up, down)
                        })
                        .collect()
                }
                Err(e) => note = Some(e),
            },
        }
    }
    let has_text = text.is_some();
    let editable = !wiki_save.is_empty();
    let text = text.unwrap_or_default();
    let can_comment = !act.is_empty();
    let new_card = (tab == Tab::Board && repo.is_some() && note.is_none())
        .then(|| act_json(serde_json::json!({"action": "new_card", "repo": key})));
    let new_page = (tab == Tab::Wiki && repo.is_some() && !has_text && note.is_none())
        .then(|| act_json(serde_json::json!({"action": "wiki_save", "repo": key})));
    Ok(view! {
        shell(title: "Discussions & wiki · GitKraft".to_string(), nav: nav(session, "community"), vars: session.css_vars(), token: session.token().to_string(),
            <h1>"Discussions & wiki"</h1>
            <nav class="tabs">for (href, label, on) in repo_links { <a href=(href) class=(if on { "on" } else { "" })>(label)</a> }</nav>
            <nav class="tabs">for (href, label, on) in tab_links { <a href=(href) class=(if on { "on" } else { "" })>(label)</a> }</nav>
            if repo.is_none() { <p class="dim">"Add repos to your dashboard sections to browse their discussions and wiki."</p> }
            if let Some(n) = note { <div class="note warn">(n)</div> }
            for (href, title, meta, mv, up, down) in list {
                <div class="row">if href.is_empty() { (title) } else { <a href=(href)>(title)</a> }" "<span class="meta small">(meta)</span>
                    if !mv.is_empty() { " "<button data-act=(mv) data-ask="Move to which column? (name, or the start of it)" data-field="column" onclick="actBtn(this)">"Move…"</button> }
                    if !up.is_empty() { " "<button data-act=(up) title="One place up in its column" onclick="actBtn(this)">"↑"</button> }
                    if !down.is_empty() { " "<button data-act=(down) title="One place down in its column" onclick="actBtn(this)">"↓"</button> }
                </div>
            }
            if let Some(card) = new_card {
                <h2>"New card"</h2>
                <input id="ctitle" placeholder="Title">
                <input id="ccolumn" placeholder="Column (optional)">
                <div class="bar"><button class="primary" data-act=(card) data-title="ctitle" data-column="ccolumn" onclick="actBtn(this)">"Add card"</button></div>
            }
            if let Some(create) = new_page {
                <h2>"New page"</h2>
                <input id="wtitle" placeholder="Title">
                <textarea id="wiki-new" placeholder="Markdown"></textarea>
                <div class="bar"><button class="primary" data-act=(create) data-from="wiki-new" data-field="content" data-title="wtitle" onclick="actBtn(this)">"Create page"</button></div>
            }
            if !heading.is_empty() { <h2>(heading)</h2> }
            if has_text && !editable { <div class="panel"><pre>(text.clone())</pre></div> }
            if editable {
                <textarea id="wiki" rows="18">(text.clone())</textarea>
                <div class="bar"><button class="primary" data-act=(wiki_save.clone()) data-from="wiki" data-field="content" onclick="actBtn(this)">"Save page"</button></div>
            }
            for (who, when, body, reply, is_reply, answer) in comments {
                <div class=(if is_reply { "comment reply" } else { "comment" })><b>(who)</b>" "<span class="meta small">(when)</span><pre>(body)</pre>
                    if !reply.is_empty() { <button data-act=(reply) data-ask="Your reply" onclick="actBtn(this)">"Reply"</button> }
                    if !answer.is_empty() { <button data-act=(answer) data-confirm="Mark this comment as the answer?" title="Mark as the discussion's answer" onclick="actBtn(this)">"Mark as answer"</button> }
                </div>
            }
            if can_comment {
                <textarea id="note" placeholder="Write a comment"></textarea>
                <div class="bar"><button class="primary" data-act=(act) data-from="note" onclick="actBtn(this)">"Comment"</button></div>
            }
        )
    })
}

#[page("/inbox")]
async fn inbox(cx: &Cx) -> Result<impl View> {
    let session: &Session = app_context(cx);
    let engine = session.engine();
    let saved: Vec<(String, String, String)> = engine
        .inbox
        .entries()
        .iter()
        .map(|e| {
            (
                format!("{} · {}", e.alert.headline(), e.alert.title),
                if e.read {
                    "mu".to_string()
                } else {
                    "acc".to_string()
                },
                ago(Some(e.at)),
            )
        })
        .collect();
    let inbox_section = gitkraft_settings::dashboard::Section {
        name: "Inbox".into(),
        kind: gitkraft_settings::dashboard::SectionKind::Inbox,
        repos: vec![],
        involvement: None,
        state: Default::default(),
        label: None,
        branch: None,
        hidden: false,
    };
    let live = session.hub().load_section(&inbox_section).await;
    let rows = rows_of(&live);
    let errors = live.errors().to_vec();
    let triage = act_json(serde_json::json!({"action": "triage"}));
    Ok(view! {
        shell(title: "Inbox · GitKraft".to_string(), nav: nav(session, "inbox"), vars: session.css_vars(), token: session.token().to_string(),
            <h1>"Inbox"</h1>
            <div class="bar"><button data-act=(triage) data-show="ai" title="AI sorts the inbox into now / fyi / ignore (a draft; hosts must allow it with `gitkraft-tui ai-allow HOST triage`)" onclick="actBtn(this)">"Triage"</button></div>
            <pre id="ai" class="panel" hidden="hidden"></pre>
            for e in errors { <div class="note err">(e)</div> }
            <table>
                for r in rows {
                    <tr><td class="mark"><span class=(r.class)>(r.mark)</span></td><td><a href=(r.href)>(r.title)</a><div class="meta small">(r.meta)</div></td></tr>
                }
            </table>
            if !saved.is_empty() {
                <h2>"Raised by the poller"</h2>
                <table>
                    for (text, class, when) in saved { <tr><td class=(class)>(text)</td><td class="meta">(when)</td></tr> }
                </table>
            }
        )
    })
}

/// SSH keys of every account, with set-up, test and removal.
#[page("/account")]
async fn account_page(cx: &Cx) -> Result<impl View> {
    use crate::actions::{SignIn, signin_status};
    let session: &Session = app_context(cx);
    let status = signin_status();
    let (waiting, line, is_err) = match &status {
        SignIn::Idle => (false, String::new(), false),
        SignIn::Waiting { what, code, url } => (
            true,
            format!("Signing in to {what}: enter {code} at {url}, then approve. Waiting…"),
            false,
        ),
        SignIn::Done(t) => (false, t.clone(), false),
        SignIn::Failed(e) => (false, format!("Sign-in failed: {e}"), true),
    };
    let github = act_json(serde_json::json!({"action": "sign_in", "target": "github"}));
    let copilot = act_json(serde_json::json!({"action": "sign_in", "target": "copilot"}));
    let choice = gitkraft_hub::ai::AiChoice::load();
    let now = choice
        .harness
        .clone()
        .or_else(|| choice.provider.clone())
        .unwrap_or_default();
    let model_now = choice.harness.as_ref().map_or_else(
        || choice.model.clone().unwrap_or_default(),
        |_| choice.harness_model.clone().unwrap_or_default(),
    );
    let ai_items: Vec<(String, String)> = tokio::task::spawn_blocking(|| {
        gitkraft_hub::assistant::catalog(None, true)
            .into_iter()
            .filter(|i| {
                i.agent
                    != gitkraft_hub::assistant::Agent::Harness(
                        gitkraft_hub::agent_watch::HarnessKind::Builtin,
                    )
            })
            .map(|i| {
                let id = match i.agent {
                    gitkraft_hub::assistant::Agent::Provider(p) => p.id.to_string(),
                    gitkraft_hub::assistant::Agent::Harness(h) => h.name().to_string(),
                };
                (id, i.to_string())
            })
            .collect()
    })
    .await
    .unwrap_or_default();
    let refresh = if waiting {
        "<script>setTimeout(()=>location.reload(),3000)</script>"
    } else {
        ""
    };
    let busy = waiting;
    Ok(view! {
        shell(title: "Sign in · GitKraft".to_string(), nav: nav(session, "account"), vars: session.css_vars(), token: session.token().to_string(),
            <h1>"Sign in"</h1>
            <div class="meta">"A code appears here and github.com opens; type the code there and approve. No token to paste."</div>
            if !line.is_empty() { <div class=(if is_err { "err" } else { "panel" })>(line)</div> }
            <h2>"GitHub (pull requests, issues, CI)"</h2>
            <div class="bar"><button class="primary" disabled=(busy) data-act=(github) onclick="actBtn(this)">"Sign in with GitHub"</button></div>
            <h2>"GitHub Copilot (AI drafts)"</h2>
            <div class="bar"><button class="primary" disabled=(busy) data-act=(copilot) onclick="actBtn(this)">"Sign in with Copilot"</button></div>
            <h2>"What answers the AI drafts"</h2>
            <div class="meta">"✓ = set up here: a key, a sign-in, or an agent harness on the PATH. Commit drafts, pull request summaries and CI explanations use it."</div>
            <div class="bar">
                <select id="ai-who" data-v=(now)>
                    for (id, label) in ai_items { <option value=(id)>(label)</option> }
                </select>
                <input id="ai-model" placeholder="model (empty: its default)" value=(model_now)/>
                <button onclick="act({action:'ai_pick',who:document.getElementById('ai-who').value,model:document.getElementById('ai-model').value})">"Use"</button>
            </div>
            (Unescaped::new_unchecked(refresh.to_string()))
        )
    })
}

#[page("/keys")]
async fn keys_page(cx: &Cx) -> Result<impl View> {
    let session: &Session = app_context(cx);
    let mine = match session.ssh_dir() {
        Some(dir) => {
            let dir = dir.to_path_buf();
            tokio::task::spawn_blocking(move || {
                gitkraft_hub::keys::local_fingerprints(&dir, &gitkraft_platforms::ssh::SystemSsh)
            })
            .await
            .unwrap_or_default()
        }
        None => Vec::new(),
    };
    let data = gitkraft_hub::keys::load(session.hub(), &mine).await;
    let can_change = session.ssh_dir().is_some();
    let hosts: Vec<(String, String, String)> = data
        .hosts
        .iter()
        .map(|h| {
            (
                h.clone(),
                act_json(serde_json::json!({"action": "ssh_setup", "host": h})),
                act_json(serde_json::json!({"action": "ssh_test", "host": h})),
            )
        })
        .collect();
    let rows: Vec<(String, String, String, String, String, bool)> = data
        .rows
        .iter()
        .map(|r| {
            (
                r.host.clone(),
                r.key.title.clone(),
                r.key.fingerprint.clone().unwrap_or_default(),
                ago(r.key.created_at),
                act_json(
                    serde_json::json!({"action": "ssh_revoke", "host": r.host, "id": r.key.id}),
                ),
                r.mine,
            )
        })
        .collect();
    let errors = data.errors.clone();
    Ok(view! {
        shell(title: "SSH keys · GitKraft".to_string(), nav: nav(session, "keys"), vars: session.css_vars(), token: session.token().to_string(),
            <h1>"SSH keys"</h1>
            <div class="meta">"● = a key of this machine. Set-up creates or reuses this machine's key, registers it, and adds a marked block to ~/.ssh/config."</div>
            for e in errors { <div class="err">(e)</div> }
            <table>
                for (host, setup, test) in hosts {
                    <tr>
                        <td>(host)</td>
                        <td>
                            if can_change {
                                <button data-act=(setup) onclick="actBtn(this)">"Set up ssh"</button>
                                <button data-act=(test) onclick="actBtn(this)">"Test"</button>
                            }
                        </td>
                    </tr>
                }
            </table>
            <h2>"Registered keys"</h2>
            <table>
                for (host, title, fp, when, revoke, mine) in rows {
                    <tr>
                        <td class="mark">(if mine { "●" } else { "" })</td>
                        <td>(host)</td>
                        <td>(title)<div class="meta small"><code>(fp)</code></div></td>
                        <td class="meta">(when)</td>
                        <td><button data-act=(revoke) data-confirm="Remove this key from the account?" onclick="actBtn(this)">"Remove"</button></td>
                    </tr>
                }
            </table>
        )
    })
}

struct AgentRow {
    select: String,
    selected: bool,
    name: String,
    mark: &'static str,
    mark_class: &'static str,
    kind: &'static str,
    schedule: String,
    detail: String,
    bad: bool,
}

struct RepoRow {
    toggle: String,
    on: bool,
    key: String,
    tags: String,
}

/// The routine being edited, as the form shows it.
struct Editing {
    name: String,
    kind: &'static str,
    is_task: bool,
    enabled: bool,
    description: String,
    schedule: String,
    /// Who can run it: (value, harness, model, label).
    agents: Vec<(String, String, String, String)>,
    /// The value of the entry it runs on.
    agent_now: String,
    model: String,
    prompt: String,
    workdir: String,
    toggle: String,
    run: String,
    hint: &'static str,
    projects: Vec<(String, String)>,
    flags: Vec<(String, bool, String)>,
    globs: String,
    next: String,
}

#[page("/agents")]
async fn agents_page(cx: &Cx) -> Result<impl View> {
    use gitkraft_hub::agent_watch::{AgentAction as A, AgentsState, Flag, Kind, config::SCHEDULES};
    let session: &Session = app_context(cx);
    session.with_agents(|a| a.reload());
    session.agent_repos(false).await;
    let now = chrono::Local::now().naive_local();
    let agents = tokio::task::spawn_blocking(|| gitkraft_hub::assistant::catalog(None, false))
        .await
        .unwrap_or_default();
    let page = session.with_agents(|a| {
        a.mark_seen();
        let act = |op: A| act_json(serde_json::json!({"action": "agent", "op": op}));
        let jobs: Vec<AgentRow> = a
            .cfg
            .jobs
            .iter()
            .enumerate()
            .map(|(i, j)| {
                let report = a.history.get(&j.name).and_then(|h| h.first());
                let next = j
                    .parsed_schedule()
                    .ok()
                    .and_then(|s| s.next(now, report.map(AgentsState::started)));
                let bad = report.is_some_and(|r| r.needs_you());
                let running = a.running.as_deref() == Some(j.name.as_str());
                AgentRow {
                    select: act(A::SelectJob(i)),
                    selected: i == a.row,
                    name: j.name.clone(),
                    mark: if running {
                        "◌"
                    } else if !j.enabled {
                        "○"
                    } else {
                        "●"
                    },
                    mark_class: if running {
                        "acc"
                    } else if !j.enabled {
                        "mu"
                    } else if bad {
                        "err"
                    } else {
                        "ok"
                    },
                    kind: j.kind.name(),
                    schedule: j.schedule.clone(),
                    detail: format!(
                        "{} · {}",
                        if j.enabled {
                            format!("next {}", AgentsState::when(next))
                        } else {
                            "paused".into()
                        },
                        report.map_or("never ran".to_string(), |r| r.line())
                    ),
                    bad,
                }
            })
            .collect();
        let shown = a.shown_repos();
        let watched = shown.iter().filter(|(_, w)| *w).count();
        let total = a.repos.as_ref().map_or(0, Vec::len);
        let repos: Vec<RepoRow> = shown
            .iter()
            .enumerate()
            .map(|(i, (info, on))| RepoRow {
                toggle: act(A::CheckRepo(i)),
                on: *on,
                key: info.repo.key(),
                tags: [
                    Some(if info.private { "private" } else { "public" }),
                    info.fork.then_some("fork"),
                    info.archived.then_some("archived"),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · "),
            })
            .collect();
        let editing = a.job().map(|j| Editing {
            name: j.name.clone(),
            kind: j.kind.name(),
            is_task: j.kind == Kind::Task,
            enabled: j.enabled,
            description: j.description.clone().unwrap_or_default(),
            schedule: j.schedule.clone(),
            agents: agents
                .iter()
                .enumerate()
                .map(|(n, i)| {
                    let (h, m) = i.agent.for_routine();
                    (n.to_string(), h.name().to_string(), m.unwrap_or_default(), i.to_string())
                })
                .collect(),
            agent_now: agents
                .iter()
                .position(|i| i.agent.runs(j.harness, j.model.as_deref()))
                .map(|n| n.to_string())
                .unwrap_or_default(),
            model: j.model.clone().unwrap_or_default(),
            prompt: j.prompt.clone().unwrap_or_default(),
            workdir: j.workdir.clone().unwrap_or_default(),
            toggle: act(A::ToggleEnabled),
            run: act_json(serde_json::json!({"action": "agent_run", "job": j.name})),
            hint: if !j.harness.headless() {
                "This harness opens an editor with the prompt: no answer comes back here."
            } else {
                "Hosts must allow it first: gitkraft-tui ai-allow HOST watch. It only reads: nothing is pushed, merged or edited."
            },
            projects: vec![
                (format!("Visibility: {}", j.projects.visibility.name()), act(A::NextVisibility)),
                (format!("Forge: {}", j.projects.describe()), act(A::NextHost)),
            ],
            flags: vec![
                ("inbox".into(), j.notify.inbox, act(A::Flip(Flag::Inbox))),
                ("system notification".into(), j.notify.system, act(A::Flip(Flag::System))),
                ("forks".into(), j.projects.forks, act(A::Flip(Flag::Forks))),
                ("archived".into(), j.projects.archived, act(A::Flip(Flag::Archived))),
            ],
            globs: a.globs_text(),
            next: AgentsState::when(a.next(now)),
        });
        let picks: Vec<(String, String, bool)> = a
            .job()
            .and_then(|j| a.history.get(&j.name))
            .map(|h| {
                h.iter()
                    .enumerate()
                    .map(|(i, r)| {
                        (
                            format!(
                                "{}{}",
                                if i == a.report_row { "▸ " } else { "" },
                                r.started.with_timezone(&chrono::Local).format("%d %b %H:%M")
                            ),
                            act(A::PickReport(i)),
                            r.needs_you(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let report = a.shown_report().map(|r| {
            (
                format!(
                    "{} · {}",
                    r.started.with_timezone(&chrono::Local).format("%a %d %b %H:%M"),
                    r.line()
                ),
                r.markdown(),
                r.needs_you(),
            )
        });
        let history: Vec<usize> = a
            .job()
            .and_then(|j| a.history.get(&j.name))
            .map(|h| {
                h.iter()
                    .rev()
                    .map(|r| r.findings.len().max(r.attention))
                    .collect()
            })
            .unwrap_or_default();
        let svc_on = a.service_on();
        let svc_line = a.service_line().unwrap_or_default();
        let svc_class = match (&a.service, svc_on) {
            (Some(st), true) if st.alive(chrono::Utc::now()) => "ok",
            (_, true) => "warn",
            _ => "mu",
        };
        (
            jobs,
            repos,
            format!("{watched} of {total} watched"),
            editing,
            report,
            history,
            picks,
            a.repo_errors.clone(),
            a.load_error.clone(),
            a.running.is_some(),
            a.auto,
            (svc_on, svc_line, svc_class, a.service_warning()),
        )
    });
    let (
        jobs,
        repos,
        count,
        editing,
        report,
        history,
        picks,
        errors,
        load_error,
        running,
        auto,
        svc,
    ) = page;
    let (svc_on, svc_line, svc_class, svc_warn) = svc;
    let run_flag = if running { "yes" } else { "" };
    let add = act_json(serde_json::json!({"action": "agent_add"}));
    let globs_act = act_json(serde_json::json!({"action": "agent_globs"}));
    let delete = act_json(serde_json::json!({"action": "agent", "op": "delete_job"}));
    let starters: Vec<(String, &str, &str)> = gitkraft_hub::agent_watch::templates::TEMPLATES
        .iter()
        .map(|t| {
            (
                act_json(serde_json::json!({"action": "agent", "op": {"from_template": t.name}})),
                t.name,
                t.about,
            )
        })
        .collect();
    let reload = act_json(serde_json::json!({"action": "agent_reload"}));
    let auto_act = act_json(serde_json::json!({"action": "agent", "op": "toggle_auto"}));
    let svc_act = act_json(serde_json::json!({"action": "agent", "op": {"service": !svc_on}}));
    let only = act_json(serde_json::json!({"action": "agent", "op": "only_checked"}));
    let all = act_json(serde_json::json!({"action": "agent", "op": "all_again"}));
    let save = act_json(serde_json::json!({}));
    let max = history.iter().copied().max().unwrap_or(0).max(1);
    let bars: Vec<(usize, usize)> = history.iter().map(|n| (*n, 4 + n * 40 / max)).collect();
    let presets: Vec<&str> = SCHEDULES.to_vec();
    Ok(view! {
        shell(title: "Routines · GitKraft".to_string(), nav: nav(session, "agents"), vars: session.css_vars(), token: session.token().to_string(),
            <div class="head" data-running=(run_flag)>
                <h1>"Routines"</h1>
                <span class="meta">"AI routines on a schedule, over the projects you pick. They only read: nothing is pushed, merged or edited."</span>
                <span class="grow"></span>
                <button data-act=(reload) onclick="actBtn(this)">"Reload"</button>
            </div>
            if let Some(e) = load_error { <div class="err">(e)</div> }
            <div class="panel svc">
                <span class=(svc_class)>"●"</span>" "<b>"Run when GitKraft is closed"</b>
                <div class="meta">(svc_line)</div>
                if let Some(w) = svc_warn { <div class="warn">(w)</div> }
                <div class="bar">
                    <button class=(if svc_on { "" } else { "primary" }) data-act=(svc_act) onclick="actBtn(this)">(if svc_on { "Turn off" } else { "Turn on" })</button>
                    <button data-act=(auto_act) onclick="actBtn(this)" title="While this page's server is up it starts due routines itself">(if auto { "Pause while open" } else { "Resume while open" })</button>
                    if running { <span class="meta">"A routine is running…"</span> }
                </div>
                if running {
                    <pre class="live">(gitkraft_hub::agent_watch::live::tail(8).join("\n"))</pre>
                }
            </div>
            <div class="rt">
                <div class="rtlist">
                    if jobs.is_empty() { <div class="panel meta">"No routines yet. Create the first one below."</div> }
                    for r in jobs {
                        <button class=(if r.selected { "rcard sel" } else { "rcard" }) data-act=(r.select) onclick="actBtn(this)">
                            <span class=(r.mark_class)>(r.mark)</span>" "<b>(r.name)</b>
                            <span class="chip">(r.kind)</span>
                            <div class="meta small">(r.schedule)" · "<span class=(if r.bad { "err" } else { "" })>(r.detail)</span></div>
                        </button>
                    }
                    <div class="panel newrt">
                        <b>"Start from a template"</b>
                        for (act, name, about) in starters {
                            <button class="rcard" data-act=(act) onclick="actBtn(this)">
                                <b>(name)</b>
                                <div class="meta small">(about)</div>
                            </button>
                        }
                    </div>
                    <div class="panel newrt">
                        <b>"Or a blank routine"</b>
                        <div class="bar">
                            <input id="agent-name" placeholder="name, e.g. morning-digest">
                            <select id="agent-kind">
                                <option value="task">"Task: runs your instructions"</option>
                                <option value="ci">"CI watch: explains what is red"</option>
                            </select>
                            <button class="primary" data-act=(add) data-from="agent-name" data-field="name" data-kind="agent-kind" onclick="actBtn(this)">"Create"</button>
                        </div>
                    </div>
                </div>
                <div class="rtedit">
                    if let Some(e) = editing {
                        <div class="panel">
                            <div class="head">
                                <h2>(e.name.clone())</h2>
                                <span class="meta">(if e.enabled { format!("next {}", e.next) } else { "paused".to_string() })</span>
                                <span class="grow"></span>
                                <button data-act=(e.toggle) onclick="actBtn(this)">(if e.enabled { "Pause" } else { "Enable" })</button>
                                <button class="primary" data-act=(e.run) onclick="actBtn(this)">"Run now"</button>
                                <button class="danger" data-act=(delete) onclick="if(confirm('Delete this routine? Its reports stay on disk.'))actBtn(this)">"Delete"</button>
                            </div>
                            <div class="form">
                                <label>"What it is for"<input type="text" id="rt-desc" value=(e.description) placeholder="optional, shown in lists"></label>
                                <div class="row2">
                                    <label>"Kind"
                                        <select id="rt-kind" data-v=(e.kind)>
                                            <option value="task">"Task: runs your instructions"</option>
                                            <option value="ci">"CI watch: explains what is red"</option>
                                        </select>
                                    </label>
                                    <label>"Who runs it"
                                        <select id="rt-agent" data-v=(e.agent_now) onchange="rtPick(this)">
                                            for (n, h, m, label) in e.agents.clone() {
                                                <option value=(n) data-harness=(h) data-model=(m)>(label)</option>
                                            }
                                        </select>
                                    </label>
                                </div>
                                <div class="row2">
                                    <label>"When"<input type="text" id="rt-schedule" value=(e.schedule) list="rt-presets" placeholder="daily 08:00 · weekdays 07:30 · sat,sun 10:00 · every 6h"></label>
                                    <label>"Model"<input type="text" id="rt-model" value=(e.model) placeholder="empty: the harness default"></label>
                                </div>
                                <datalist id="rt-presets">for p in presets.clone() { <option value=(p)></option> }</datalist>
                                <div class="bar">
                                    <span class="meta small">"Pick a time:"</span>
                                    for p in presets { <button type="button" class="chip" data-v=(p) onclick="document.getElementById('rt-schedule').value=this.dataset.v">(p)</button> }
                                </div>
                                <label>(if e.is_task { "Instructions: what the agent should do" } else { "Instructions (empty: the built-in CI instructions)" })
                                    <textarea id="rt-prompt" placeholder="e.g. Summarise what merged yesterday and list pull requests waiting on me.">(e.prompt)</textarea>
                                </label>
                                <label>"Starts in folder (tasks; empty: a temp folder)"<input type="text" id="rt-workdir" value=(e.workdir) placeholder="/path/to/checkout"></label>
                                <div class="bar"><button class="primary" data-act=(save) onclick="rtSave(this)">"Save"</button><span class="meta small">(e.hint)</span></div>
                            </div>
                        </div>
                        <div class="panel">
                            <b>"Projects"</b>
                            <div class="bar">
                                for (label, act) in e.projects { <button data-act=(act) onclick="actBtn(this)">(label)</button> }
                                for (label, on, act) in e.flags { <button data-act=(act) onclick="actBtn(this)">(if on { "☑ " } else { "☐ " })(label)</button> }
                            </div>
                            <div class="bar">
                                <input id="agent-globs" value=(e.globs) placeholder="globs: github.com/me/** !*/*/old" size="48">
                                <button data-act=(globs_act) data-from="agent-globs" data-field="globs" onclick="actBtn(this)">"Save globs"</button>
                            </div>
                            <details>
                                <summary>"Repositories: "(count)</summary>
                                <div class="bar">
                                    <button data-act=(only) onclick="actBtn(this)">"Only checked"</button>
                                    <button data-act=(all) onclick="actBtn(this)">"All again"</button>
                                </div>
                                for e in errors { <div class="err">(e)</div> }
                                <table>
                                    for r in repos {
                                        <tr>
                                            <td><button data-act=(r.toggle) onclick="actBtn(this)">(if r.on { "☑ " } else { "☐ " })(r.key)</button></td>
                                            <td class="meta">(r.tags)</td>
                                        </tr>
                                    }
                                </table>
                            </details>
                        </div>
                    }
                    if !bars.is_empty() {
                        <div class="panel">
                            <b>"Needs you, per run"</b>
                            <div class="bars">
                                for (n, h) in bars {
                                    <span class="bar" title=(format!("{n} items")) style=(format!("display:inline-block;width:10px;margin-right:2px;background:var(--err);height:{h}px"))></span>
                                }
                            </div>
                        </div>
                    }
                    if let Some((title, md, bad)) = report {
                        <div class="panel">
                            <b>"Latest report"</b>
                            <div class="bar">
                                for (label, act, bad) in picks {
                                    <button data-act=(act) onclick="actBtn(this)" class=(if bad { "err" } else { "" })>(label)</button>
                                }
                            </div>
                            <div class=(if bad { "err" } else { "meta" })>(title)</div>
                            <div class="md">(Unescaped::new_unchecked(crate::markdown::to_html(&md)))</div>
                        </div>
                    }
                </div>
            </div>
        )
    })
}

#[page("/notify")]
async fn notify(cx: &Cx) -> Result<impl View> {
    let session: &Session = app_context(cx);
    let config = session.notify_config();
    let engine = session.engine();
    let dash = session.dashboard();
    let mut keys: Vec<String> = config.projects.keys().cloned().collect();
    keys.extend(dash.sections.iter().flat_map(|s| s.repos.iter().cloned()));
    keys.sort();
    keys.dedup();
    let now = Utc::now();
    let rows: Vec<(String, String, String, String, bool)> = keys
        .into_iter()
        .map(|key| {
            let eff = config.resolve(&key, None);
            let st = engine.status.repos.get(&key).cloned().unwrap_or_default();
            let s = status(
                &StatusInput {
                    enabled: eff.enabled,
                    muted_until: engine.state.muted_until(&key),
                    last_poll: st.last_poll,
                    last_error: st.last_error,
                    poller_heartbeat: engine.status.heartbeat,
                    interval: eff.poll_interval,
                },
                now,
            );
            let on = eff.enabled;
            (
                key.clone(),
                s.glyph(true).to_string(),
                s.describe(now),
                act_json(serde_json::json!({"action": "notify_toggle", "repo": key, "on": !on})),
                on,
            )
        })
        .collect();
    let global_on = config.defaults.enabled.unwrap_or(false);
    let global =
        act_json(serde_json::json!({"action": "notify_toggle", "repo": "", "on": !global_on}));
    let mode = if engine
        .status
        .heartbeat
        .is_some_and(|h| now - h < Duration::minutes(5))
    {
        engine.status.mode.clone()
    } else {
        "not running".to_string()
    };
    Ok(view! {
        shell(title: "Notifications · GitKraft".to_string(), nav: nav(session, "notify"), vars: session.css_vars(), token: session.token().to_string(),
            <h1>"Notifications"</h1>
            <div class="meta">(format!("poller: {mode} · start it with `gitkraft-tui notify --daemon`"))</div>
            <div class="bar"><button data-act=(global) onclick="actBtn(this)">(if global_on { "Turn all off" } else { "Turn all on" })</button></div>
            <table>
                for (key, glyph, text, toggle, on) in rows {
                    <tr>
                        <td class="mark"><code>(glyph)</code></td>
                        <td>(key)<div class="meta small">(text)</div></td>
                        <td><button data-act=(toggle) onclick="actBtn(this)">(if on { "Turn off" } else { "Turn on" })</button></td>
                    </tr>
                }
            </table>
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitkraft_hub::SectionResult;
    use gitkraft_platforms::model::{Notification, PullRequest, User};

    fn repo() -> RepoId {
        RepoId::new("github.com", "o", "r")
    }

    #[test]
    fn pr_rows_link_to_the_pr_page_and_show_checks() {
        let pr = |n, checks, draft| PullRequest {
            repo: repo(),
            number: n,
            title: format!("t{n}"),
            author: User {
                login: "a".into(),
                avatar_url: None,
            },
            checks,
            draft,
            ..PullRequest::default()
        };
        let rows = rows_of(&SectionData::Prs(SectionResult {
            items: vec![
                pr(1, Some(ChecksState::Failure), false),
                pr(2, None, true),
                pr(3, None, false),
            ],
            errors: vec![],
        }));
        assert_eq!(rows[0].href, "/pr?repo=github.com%2Fo%2Fr&n=1");
        assert_eq!((rows[0].mark, rows[0].class), ("✘", "err"));
        assert_eq!((rows[1].mark, rows[1].class), ("◌", "mu"));
        assert_eq!((rows[2].mark, rows[2].class), ("●", "ok"));
        assert_eq!(rows[0].title, "#1 t1");
        assert!(rows[0].meta.starts_with("o/r · a"));
    }

    #[test]
    fn inbox_rows_link_into_the_app_when_they_can() {
        let n = |kind, number| Notification {
            id: "1".into(),
            repo: Some(repo()),
            kind,
            number,
            title: "t".into(),
            reason: NotificationReason::ReviewRequested,
            unread: true,
            updated_at: None,
            url: "https://github.com/o/r/pull/1".into(),
        };
        let rows = rows_of(&SectionData::Inbox(SectionResult {
            items: vec![
                n(SubjectKind::PullRequest, Some(1)),
                n(SubjectKind::Issue, Some(2)),
                n(SubjectKind::Release, None),
            ],
            errors: vec![],
        }));
        assert_eq!(rows[0].href, "/pr?repo=github.com%2Fo%2Fr&n=1");
        assert_eq!(rows[1].href, "/issue?repo=github.com%2Fo%2Fr&n=2");
        assert_eq!(rows[2].href, "https://github.com/o/r/pull/1");
        assert!(rows[0].meta.starts_with("review requested"));
    }

    #[test]
    fn relative_times_step_through_units() {
        let ago = |d: Duration| gitkraft_core_relative(Utc::now() - d);
        assert_eq!(ago(Duration::seconds(5)), "just now");
        assert_eq!(ago(Duration::minutes(5)), "5m ago");
        assert_eq!(ago(Duration::hours(5)), "5h ago");
        assert_eq!(ago(Duration::days(5)), "5d ago");
        assert_eq!(ago(Duration::days(100)), "3mo ago");
    }

    #[test]
    fn diff_lines_get_their_colour_class() {
        for (line, class) in [
            ("+x", "add"),
            ("-x", "del"),
            ("@@ -1 +1 @@", "hunk"),
            (" ctx", "ctx"),
            ("+++ b/f", "ctx"),
            ("--- a/f", "ctx"),
            ("diff --git a b", "ctx"),
        ] {
            assert_eq!(diff_class(line), class, "{line}");
        }
    }
}
