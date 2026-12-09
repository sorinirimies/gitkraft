//! The tools that change things. Registered only when the server runs with `--write`.

use std::collections::BTreeMap;

use gitkraft_hub::args;
use gitkraft_hub::dispatch::{Dispatch, start};
use gitkraft_platforms::model::{MergeOptions, ReviewVerdict};
use rmcp::handler::server::wrapper::Parameters;
use rmcp::{schemars, tool, tool_router};
use serde::Deserialize;
use serde_json::json;

use crate::server::{GitkraftServer, ToolResult, failed, invalid, kind_of, out};

/// Post a comment.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct CommentArgs {
    /// `host/owner/name`; default: the current checkout.
    pub repo: Option<String>,
    /// `pr` or `issue`.
    pub kind: String,
    /// Number.
    pub number: u64,
    /// Markdown text.
    pub body: String,
}

/// Run or switch an agent-watch job.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct AgentJobArgs {
    /// The job's name (from `agent_jobs`).
    pub job: String,
    /// For `agent_set_enabled`: true to switch it on, false to pause it.
    pub on: Option<bool>,
}

/// Create or change a routine; only what is given changes.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct AgentSaveArgs {
    /// The routine's name; a new one is created.
    pub job: String,
    /// `ci` (watch CI and explain what is red) or `task` (run `prompt` over the projects).
    pub kind: Option<String>,
    /// A line about what it is for.
    pub description: Option<String>,
    /// When: `daily 08:00`, `weekdays 07:30`, `sat,sun 10:00`, `every 6h`.
    pub schedule: Option<String>,
    /// `builtin`, `pi`, `copilot`, `vscode` or `zed`.
    pub harness: Option<String>,
    /// The model for the harness.
    pub model: Option<String>,
    /// The instructions (the whole job of a task). Empty clears them.
    pub prompt: Option<String>,
    /// The folder a task's agent starts in.
    pub workdir: Option<String>,
    /// Switched on.
    pub enabled: Option<bool>,
    /// `all`, `public` or `private`.
    pub visibility: Option<String>,
    /// Only these hosts (replaces the list).
    pub hosts: Option<Vec<String>>,
    /// Only repositories matching these globs on `host/owner/name` (replaces the list).
    pub include: Option<Vec<String>>,
    /// Never these globs (replaces the list).
    pub exclude: Option<Vec<String>>,
    /// Include forks.
    pub forks: Option<bool>,
    /// Include archived repositories.
    pub archived: Option<bool>,
    /// Put findings in the GitKraft inbox.
    pub inbox: Option<bool>,
    /// Send a system notification.
    pub system: Option<bool>,
}

/// Switch the background service.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct ServiceArgs {
    /// true: routines run even when GitKraft is closed; false: only while it is open.
    pub on: bool,
}

/// A comment on a discussion.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct DiscussionCommentArgs {
    /// `host/owner/name`; default: the current checkout.
    pub repo: Option<String>,
    /// Discussion number.
    pub number: u64,
    /// Markdown text.
    pub body: String,
}

/// Mark a comment of a discussion as its answer.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct DiscussionAnswerArgs {
    /// `host/owner/name`; default: the current checkout.
    pub repo: Option<String>,
    /// Discussion number.
    pub number: u64,
    /// The `id` of the top-level comment that answers it (from the `discussions` tool).
    pub comment_id: u64,
}

/// Answer a comment of a discussion.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct DiscussionReplyArgs {
    /// `host/owner/name`; default: the current checkout.
    pub repo: Option<String>,
    /// Discussion number.
    pub number: u64,
    /// The `id` of the comment to answer (from the `discussions` tool); a reply goes to its thread.
    pub comment_id: u64,
    /// Markdown text.
    pub body: String,
}

/// Create or edit a wiki page.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct WikiSaveArgs {
    /// `host/owner/name`; default: the current checkout.
    pub repo: Option<String>,
    /// The slug of the page to edit (from the `wiki` tool); absent creates a new page.
    pub slug: Option<String>,
    /// Page title.
    pub title: String,
    /// The whole new Markdown content of the page.
    pub content: String,
    /// Commit message of the change; default `Update <title>`.
    pub message: Option<String>,
}

/// Move a board card.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct MoveCardArgs {
    /// `host/owner/name`; default: the current checkout.
    pub repo: Option<String>,
    /// Issue or pull request number of the card.
    pub number: u64,
    /// Target column: its name, or a unique start or part of it (case does not matter).
    pub column: String,
    /// Board name (or its start) when the card is on several boards.
    pub board: Option<String>,
}

/// Add a card to a board.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct NewCardArgs {
    /// `host/owner/name`; default: the current checkout.
    pub repo: Option<String>,
    /// Title of the card.
    pub title: String,
    /// Column (name or start of it); default: the board's own.
    pub column: Option<String>,
    /// Board name (or its start); default: the first board.
    pub board: Option<String>,
}

/// Move a card inside its column.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct ReorderCardArgs {
    /// `host/owner/name`; default: the current checkout.
    pub repo: Option<String>,
    /// Issue or pull request number of the card.
    pub number: u64,
    /// `up`, `down` or `top`.
    pub way: String,
    /// Board name (or its start) when the card is on several boards.
    pub board: Option<String>,
}

/// Submit a review.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct ReviewArgs {
    /// `host/owner/name`; default: the current checkout.
    pub repo: Option<String>,
    /// Pull request number.
    pub number: u64,
    /// `approve`, `request_changes` or `comment`.
    pub verdict: String,
    /// The review text (required for `request_changes` and `comment`).
    pub body: Option<String>,
}

/// Merge a pull request.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct MergeArgs {
    /// `host/owner/name`; default: the current checkout.
    pub repo: Option<String>,
    /// Pull request number.
    pub number: u64,
    /// `merge` (default), `squash` or `rebase`.
    pub method: Option<String>,
    /// `now` (default), `when_green` (auto-merge once the checks pass) or `queue` (merge queue / train).
    pub when: Option<String>,
    /// Merge past branch protection, or jump the queue (admin; the server must run with --allow-force).
    pub force: Option<bool>,
}

/// Bring a pull request's branch up to date.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct UpdateArgs {
    /// `host/owner/name`; default: the current checkout.
    pub repo: Option<String>,
    /// Pull request number.
    pub number: u64,
    /// `merge`, `rebase` or omitted for the platform's own way (GitHub merges, GitLab rebases).
    pub style: Option<String>,
}

/// A pull request.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct PrArgs {
    /// `host/owner/name`; default: the current checkout.
    pub repo: Option<String>,
    /// Pull request number.
    pub number: u64,
}

/// Close or reopen.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct OpenArgs {
    /// `host/owner/name`; default: the current checkout.
    pub repo: Option<String>,
    /// `pr` or `issue`.
    pub kind: String,
    /// Number.
    pub number: u64,
    /// `true` reopens, `false` closes.
    pub open: bool,
}

/// Change labels.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct LabelsArgs {
    /// `host/owner/name`; default: the current checkout.
    pub repo: Option<String>,
    /// `pr` or `issue`.
    pub kind: String,
    /// Number.
    pub number: u64,
    /// Label names to add (they must exist; see list_labels).
    #[serde(default)]
    pub add: Vec<String>,
    /// Label names to remove.
    #[serde(default)]
    pub remove: Vec<String>,
}

/// Re-run a CI run.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct RerunArgs {
    /// `host/owner/name`; default: the current checkout.
    pub repo: Option<String>,
    /// Run id.
    pub run_id: u64,
    /// `failed` (default) re-runs only the failed jobs, `all` every job.
    pub scope: Option<String>,
}

/// Cancel a CI run.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct CancelArgs {
    /// `host/owner/name`; default: the current checkout.
    pub repo: Option<String>,
    /// Run id.
    pub run_id: u64,
}

/// Start a workflow by hand.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub(crate) struct DispatchArgs {
    /// `host/owner/name`; default: the current checkout.
    pub repo: Option<String>,
    /// Workflow file (`ci.yml`; see list_workflows). Leave out on GitLab and Woodpecker.
    pub workflow: Option<String>,
    /// Branch or tag to run on.
    pub git_ref: String,
    /// Inputs of the workflow. They are checked against the workflow file first.
    #[serde(default)]
    pub inputs: BTreeMap<String, String>,
}

#[tool_router(router = write_router, vis = "pub(crate)")]
impl GitkraftServer {
    #[tool(
        description = "Post a comment on a pull request or issue.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    pub(crate) async fn comment(&self, Parameters(a): Parameters<CommentArgs>) -> ToolResult {
        let repo = self.repo(a.repo.as_deref())?;
        if a.body.trim().is_empty() {
            return Err(invalid("body is empty"));
        }
        self.backend(&repo)?
            .post_comment(&repo, kind_of(&a.kind)?, a.number, &a.body)
            .await
            .map_err(|e| failed("comment", e))?;
        out(&json!({"ok": true, "message": format!("commented on {}#{}", repo.key(), a.number)}))
    }

    #[tool(
        description = "Post a comment on a GitHub discussion.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    pub(crate) async fn comment_discussion(
        &self,
        Parameters(a): Parameters<DiscussionCommentArgs>,
    ) -> ToolResult {
        let repo = self.repo(a.repo.as_deref())?;
        if a.body.trim().is_empty() {
            return Err(invalid("body is empty"));
        }
        self.backend(&repo)?
            .comment_on_discussion(&repo, a.number, &a.body)
            .await
            .map_err(|e| failed("comment_discussion", e))?;
        out(
            &json!({"ok": true, "message": format!("commented on discussion {}#{}", repo.key(), a.number)}),
        )
    }

    #[tool(
        description = "Answer a comment of a GitHub discussion (a reply to a reply goes to the same thread). Find comment ids with the `discussions` tool.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    pub(crate) async fn reply_discussion(
        &self,
        Parameters(a): Parameters<DiscussionReplyArgs>,
    ) -> ToolResult {
        let repo = self.repo(a.repo.as_deref())?;
        let hub = &self.hub;
        let message = gitkraft_hub::community::reply(hub, &repo, a.number, a.comment_id, &a.body)
            .await
            .map_err(invalid)?;
        out(&json!({"ok": true, "message": message}))
    }

    #[tool(
        description = "Mark a top-level comment of a GitHub discussion as its answer (Q&A style categories only). Find comment ids with the `discussions` tool.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    pub(crate) async fn mark_answer(
        &self,
        Parameters(a): Parameters<DiscussionAnswerArgs>,
    ) -> ToolResult {
        let repo = self.repo(a.repo.as_deref())?;
        let message =
            gitkraft_hub::community::mark_answer(&self.hub, &repo, a.number, a.comment_id)
                .await
                .map_err(invalid)?;
        out(&json!({"ok": true, "message": message}))
    }

    #[tool(
        description = "Create or edit a wiki page (GitLab and Gitea/Forgejo/Codeberg; GitHub's wiki is a git repository). Send the whole new content: read the page with the `wiki` tool first.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    pub(crate) async fn save_wiki_page(
        &self,
        Parameters(a): Parameters<WikiSaveArgs>,
    ) -> ToolResult {
        let repo = self.repo(a.repo.as_deref())?;
        let message = gitkraft_hub::community::save_wiki(
            &self.hub,
            &repo,
            a.slug.as_deref(),
            &a.title,
            &a.content,
            a.message.as_deref().unwrap_or_default(),
        )
        .await
        .map_err(invalid)?;
        out(&json!({"ok": true, "message": message}))
    }

    #[tool(
        description = "Move a board card to another column (GitHub Projects v2 Status, GitLab issue board lists). See columns with the `boards` tool.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    pub(crate) async fn move_card(&self, Parameters(a): Parameters<MoveCardArgs>) -> ToolResult {
        self.move_card_inner(a).await
    }

    #[tool(
        description = "Push the checked-out branch of the checkout the server runs in to every forge remote (GitHub, Codeberg, Gitea…), one result per remote. Never forced: a remote that moved on refuses and says so; the others still get the push.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    pub(crate) async fn push_all_remotes(&self) -> ToolResult {
        let dir = self
            .dir
            .clone()
            .ok_or_else(|| invalid("the server does not run in a checkout"))?;
        let (git, project) = (self.git.clone(), self.project.clone());
        let (branch, results) = gitkraft_hub::wiki_git::blocking(move || {
            gitkraft_hub::project::push_all(git.as_ref(), &dir, &project)
        })
        .await
        .map_err(invalid)?
        .map_err(invalid)?;
        let rows: Vec<_> = results
            .iter()
            .map(|r| {
                json!({
                    "remote": r.remote,
                    "ok": r.outcome.is_ok(),
                    "message": r.outcome.as_ref().unwrap_or_else(|e| e),
                })
            })
            .collect();
        out(&json!({
            "branch": branch,
            "ok": results.iter().all(|r| r.outcome.is_ok()),
            "remotes": rows,
        }))
    }

    #[tool(
        description = "Add a card to a board (GitHub Projects: a draft card; GitLab: a new issue in the list). Optionally into a column.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    pub(crate) async fn new_card(&self, Parameters(a): Parameters<NewCardArgs>) -> ToolResult {
        let repo = self.repo(a.repo.as_deref())?;
        let message = gitkraft_hub::community::new_card(
            &self.hub,
            &repo,
            a.board.as_deref(),
            &a.title,
            a.column.as_deref(),
        )
        .await
        .map_err(invalid)?;
        out(&json!({"ok": true, "message": message}))
    }

    #[tool(
        description = "Move a board card up, down or to the top of its column (GitHub Projects only).",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    pub(crate) async fn reorder_card(
        &self,
        Parameters(a): Parameters<ReorderCardArgs>,
    ) -> ToolResult {
        let repo = self.repo(a.repo.as_deref())?;
        let shift = gitkraft_hub::community::Shift::parse(&a.way).map_err(invalid)?;
        let message = gitkraft_hub::community::reorder_card(
            &self.hub,
            &repo,
            a.board.as_deref(),
            a.number,
            shift,
        )
        .await
        .map_err(invalid)?;
        out(&json!({"ok": true, "message": message}))
    }

    async fn move_card_inner(&self, a: MoveCardArgs) -> ToolResult {
        let repo = self.repo(a.repo.as_deref())?;
        let message = gitkraft_hub::community::move_card(
            &self.hub,
            &repo,
            a.board.as_deref(),
            a.number,
            &a.column,
        )
        .await
        .map_err(invalid)?;
        out(&json!({"ok": true, "message": message}))
    }

    #[tool(
        description = "Review a pull request: approve, request changes or comment.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    pub(crate) async fn review(&self, Parameters(a): Parameters<ReviewArgs>) -> ToolResult {
        let repo = self.repo(a.repo.as_deref())?;
        let verdict = args::verdict(&a.verdict).map_err(invalid)?;
        let body = a.body.unwrap_or_default();
        if verdict != ReviewVerdict::Approve && body.trim().is_empty() {
            return Err(invalid("a review that is not an approval needs a body"));
        }
        self.backend(&repo)?
            .submit_review(&repo, a.number, verdict, &body)
            .await
            .map_err(|e| failed("review", e))?;
        out(
            &json!({"ok": true, "message": format!("reviewed {}#{} ({})", repo.key(), a.number, a.verdict)}),
        )
    }

    #[tool(
        description = "Merge a pull request: now, when the checks pass (auto-merge), or through the merge queue; as merge commit, squash or rebase. `force` merges past branch protection or jumps the queue and is refused unless the server runs with --allow-force. Replies with what happened: merged, scheduled or queued.",
        annotations(read_only_hint = false, destructive_hint = true)
    )]
    pub(crate) async fn merge_pull_request(
        &self,
        Parameters(a): Parameters<MergeArgs>,
    ) -> ToolResult {
        let repo = self.repo(a.repo.as_deref())?;
        let force = a.force.unwrap_or(false);
        if force && !self.policy.allow_force {
            return Err(invalid(
                "force merge is off: start the server with --write --allow-force to allow it",
            ));
        }
        let options = MergeOptions {
            method: args::merge_method(a.method.as_deref()).map_err(invalid)?,
            timing: args::merge_timing(a.when.as_deref()).map_err(invalid)?,
            force,
        };
        let outcome = self
            .backend(&repo)?
            .merge_with(&repo, a.number, &options)
            .await
            .map_err(|e| failed("merge", e))?;
        out(&json!({"ok": true, "message": outcome.describe(a.number)}))
    }

    #[tool(
        description = "Bring a pull request's branch up to date with its target branch.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    pub(crate) async fn update_branch(&self, Parameters(a): Parameters<UpdateArgs>) -> ToolResult {
        let repo = self.repo(a.repo.as_deref())?;
        let style = args::update_style(a.style.as_deref()).map_err(invalid)?;
        self.backend(&repo)?
            .update_branch(&repo, a.number, style)
            .await
            .map_err(|e| failed("update_branch", e))?;
        out(&json!({"ok": true, "message": format!("#{} is being updated", a.number)}))
    }

    #[tool(
        description = "Cancel a scheduled auto-merge or take a pull request out of the merge queue.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    pub(crate) async fn cancel_auto_merge(&self, Parameters(a): Parameters<PrArgs>) -> ToolResult {
        let repo = self.repo(a.repo.as_deref())?;
        self.backend(&repo)?
            .cancel_auto_merge(&repo, a.number)
            .await
            .map_err(|e| failed("cancel_auto_merge", e))?;
        out(&json!({"ok": true, "message": format!("#{} will no longer auto-merge", a.number)}))
    }

    #[tool(
        description = "Close or reopen a pull request or issue.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    pub(crate) async fn set_open(&self, Parameters(a): Parameters<OpenArgs>) -> ToolResult {
        let repo = self.repo(a.repo.as_deref())?;
        self.backend(&repo)?
            .set_open(&repo, kind_of(&a.kind)?, a.number, a.open)
            .await
            .map_err(|e| failed("set_open", e))?;
        out(
            &json!({"ok": true, "message": format!("#{} is now {}", a.number, if a.open { "open" } else { "closed" })}),
        )
    }

    #[tool(
        description = "Add and remove labels on a pull request or issue.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    pub(crate) async fn edit_labels(&self, Parameters(a): Parameters<LabelsArgs>) -> ToolResult {
        let repo = self.repo(a.repo.as_deref())?;
        if a.add.is_empty() && a.remove.is_empty() {
            return Err(invalid("give labels to add or remove"));
        }
        self.backend(&repo)?
            .edit_labels(&repo, kind_of(&a.kind)?, a.number, &a.add, &a.remove)
            .await
            .map_err(|e| failed("edit_labels", e))?;
        out(&json!({"ok": true, "message": format!("labels of #{} changed", a.number)}))
    }

    #[tool(
        description = "Re-run a CI run: only its failed jobs (default) or all of them.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    pub(crate) async fn ci_rerun(&self, Parameters(a): Parameters<RerunArgs>) -> ToolResult {
        let repo = self.repo(a.repo.as_deref())?;
        let scope = args::rerun_scope(a.scope.as_deref().unwrap_or("failed")).map_err(invalid)?;
        let ci = self.ci(&repo)?;
        let run = ci
            .run_detail(&repo, a.run_id)
            .await
            .map_err(|e| failed("ci_rerun", e))?
            .run;
        ci.rerun(&repo, &run, scope)
            .await
            .map_err(|e| failed("ci_rerun", e))?;
        out(&json!({"ok": true, "message": format!("run {} is starting again", a.run_id)}))
    }

    #[tool(
        description = "Cancel a running CI run.",
        annotations(read_only_hint = false, destructive_hint = true)
    )]
    pub(crate) async fn ci_cancel(&self, Parameters(a): Parameters<CancelArgs>) -> ToolResult {
        let repo = self.repo(a.repo.as_deref())?;
        self.ci(&repo)?
            .cancel(&repo, a.run_id)
            .await
            .map_err(|e| failed("ci_cancel", e))?;
        out(&json!({"ok": true, "message": format!("run {} cancelled", a.run_id)}))
    }

    #[tool(
        description = "Start a workflow by hand (GitHub/Gitea workflow_dispatch, a GitLab or Woodpecker pipeline) on a branch or tag, with inputs checked against the workflow file.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    pub(crate) async fn dispatch_workflow(
        &self,
        Parameters(a): Parameters<DispatchArgs>,
    ) -> ToolResult {
        let repo = self.repo(a.repo.as_deref())?;
        let d = Dispatch {
            workflow: a.workflow.unwrap_or_default(),
            git_ref: a.git_ref,
            inputs: a.inputs.into_iter().collect(),
        };
        let message = start(self.ci(&repo)?, &repo, &d)
            .await
            .map_err(|e| failed("dispatch_workflow", e))?;
        out(&json!({"ok": true, "message": message}))
    }

    #[tool(
        description = "Run an agent-watch job now: scan its projects, hand red CI to the job's harness (which may start a local agent such as `pi`), file the report. Nothing is pushed, merged or re-run. Takes minutes; the result is the report's summary line.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    pub(crate) async fn agent_run(&self, Parameters(a): Parameters<AgentJobArgs>) -> ToolResult {
        let st = self.agent_state()?;
        let job = st
            .cfg
            .job(&a.job)
            .cloned()
            .ok_or_else(|| invalid(format!("no job `{}`", a.job)))?;
        let store = st
            .store
            .clone()
            .ok_or_else(|| invalid("no report directory"))?;
        let dir = st
            .dir
            .clone()
            .ok_or_else(|| invalid("no config directory"))?;
        let o = gitkraft_hub::agent_watch::app::run_in_app(&self.hub, &job, None, &store, &dir)
            .await
            .map_err(|e| failed("agent_run", e))?;
        out(&json!({"ok": true, "result": o.report.line(), "red": o.report.findings.len()}))
    }

    #[tool(
        description = "Switch an agent-watch job on (on=true) or pause it (on=false).",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    pub(crate) async fn agent_set_enabled(
        &self,
        Parameters(a): Parameters<AgentJobArgs>,
    ) -> ToolResult {
        let on = a.on.ok_or_else(|| invalid("say on=true or on=false"))?;
        let mut st = self.agent_state()?;
        let i = st
            .cfg
            .jobs
            .iter()
            .position(|j| j.name == a.job)
            .ok_or_else(|| invalid(format!("no job `{}`", a.job)))?;
        st.row = i;
        if st.cfg.jobs[i].enabled != on {
            st.toggle_enabled()
                .map_err(|e| failed("agent_set_enabled", e))?;
        }
        out(
            &json!({"ok": true, "message": format!("{} is {}", a.job, if on { "on" } else { "paused" })}),
        )
    }

    #[tool(
        description = "Create a routine or change one (only the fields given change). A routine is scheduled: kind `ci` watches the CI of its projects, kind `task` runs your `prompt` over them with the chosen harness. It never pushes, merges or edits.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    pub(crate) async fn agent_save(&self, Parameters(a): Parameters<AgentSaveArgs>) -> ToolResult {
        use gitkraft_hub::agent_watch::{HarnessKind, Job, Kind, Visibility};
        let mut st = self.agent_state()?;
        let dir = st
            .dir
            .clone()
            .ok_or_else(|| invalid("no config directory"))?;
        let created = st.cfg.job(&a.job).is_none();
        let mut job = st
            .cfg
            .job(&a.job)
            .cloned()
            .unwrap_or_else(|| Job::new(&a.job, "daily 08:00"));
        if let Some(k) = &a.kind {
            job.kind = Kind::parse(k).ok_or_else(|| invalid("kind is `ci` or `task`"))?;
        }
        if let Some(h) = &a.harness {
            job.harness = HarnessKind::parse(h)
                .ok_or_else(|| invalid("harness is builtin, pi, copilot, vscode or zed"))?;
        }
        if let Some(v) = &a.visibility {
            job.projects.visibility = Visibility::parse(v)
                .ok_or_else(|| invalid("visibility is all, public or private"))?;
        }
        if let Some(sch) = &a.schedule {
            job.set_schedule(sch).map_err(invalid)?;
        }
        let some = |t: &Option<String>| t.clone().filter(|x| !x.trim().is_empty());
        if a.description.is_some() {
            job.description = some(&a.description);
        }
        if a.model.is_some() {
            job.model = some(&a.model);
        }
        if a.prompt.is_some() {
            job.prompt = some(&a.prompt);
        }
        if a.workdir.is_some() {
            job.workdir = some(&a.workdir);
        }
        if let Some(v) = a.enabled {
            job.enabled = v;
        }
        if let Some(v) = a.hosts {
            job.projects.hosts = v;
        }
        if let Some(v) = a.include {
            job.projects.include = v;
        }
        if let Some(v) = a.exclude {
            job.projects.exclude = v;
        }
        if let Some(v) = a.forks {
            job.projects.forks = v;
        }
        if let Some(v) = a.archived {
            job.projects.archived = v;
        }
        if let Some(v) = a.inbox {
            job.notify.inbox = v;
        }
        if let Some(v) = a.system {
            job.notify.system = v;
        }
        let warning = job
            .incomplete()
            .then_some("a task needs `prompt`: it fails until it has instructions");
        match st.cfg.job_mut(&a.job) {
            Some(slot) => *slot = job,
            None => st.cfg.add(job).map_err(invalid)?,
        }
        st.cfg.save(&dir).map_err(invalid)?;
        out(&json!({
            "ok": true,
            "created": created,
            "message": format!("{} {}", a.job, if created { "created" } else { "saved" }),
            "warning": warning,
        }))
    }

    #[tool(
        description = "Delete a routine (its reports stay on disk).",
        annotations(read_only_hint = false, destructive_hint = true)
    )]
    pub(crate) async fn agent_delete(&self, Parameters(a): Parameters<AgentJobArgs>) -> ToolResult {
        let mut st = self.agent_state()?;
        let dir = st
            .dir
            .clone()
            .ok_or_else(|| invalid("no config directory"))?;
        if !st.cfg.remove(&a.job) {
            return Err(invalid(format!("no job `{}`", a.job)));
        }
        st.cfg.save(&dir).map_err(invalid)?;
        out(&json!({"ok": true, "message": format!("{} deleted", a.job)}))
    }

    #[tool(
        description = "Switch the background service on or off. On: a tick every minute (launchd, systemd or a scheduled task) runs due routines even when GitKraft is closed. It changes the user's login services, so ask first.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    pub(crate) async fn agent_service_set(
        &self,
        Parameters(a): Parameters<ServiceArgs>,
    ) -> ToolResult {
        let mut st = self.agent_state()?;
        let msg = st
            .set_service(a.on)
            .map_err(|e| failed("agent_service_set", e))?;
        out(&json!({"ok": true, "message": msg, "status": st.service_line()}))
    }
}
