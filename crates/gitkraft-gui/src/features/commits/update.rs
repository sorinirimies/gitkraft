//! Update logic for commit-related messages.

use iced::Task;

use crate::message::Message;
use crate::state::GitKraft;

use super::commands;

/// Handle all commit-related messages, returning a [`Task`] for any follow-up
/// async work.
pub(crate) fn update(state: &mut GitKraft, message: Message) -> Task<Message> {
    match message {
        Message::SelectCommit(index) => {
            let shift_held = state.keyboard_modifiers.shift();

            if shift_held {
                // Shift+Click: range selection from anchor to clicked index.
                let anchor = state
                    .active_tab()
                    .anchor_commit_index
                    .or(state.active_tab().selected_commit);

                let range = crate::view_utils::shift_click_range(anchor, index);

                // Determine the oldest and newest commits in the selection.
                // Commits are stored newest-first, so the highest index is the oldest.
                let Some(&oldest_idx) = range.last() else {
                    return Task::none();
                };
                let newest_idx = range[0];
                let oldest_oid = state
                    .active_tab()
                    .commits
                    .get(oldest_idx)
                    .map(|c| c.oid.clone());
                let newest_oid = state
                    .active_tab()
                    .commits
                    .get(newest_idx)
                    .map(|c| c.oid.clone());
                let repo_path = state.active_tab().repo_path.clone();

                let tab = state.active_tab_mut();
                tab.selected_commits = range;
                tab.selected_commit = Some(index);
                tab.commit_range_diffs.clear();
                tab.is_loading_file_diff = true;

                if let (Some(oldest), Some(newest), Some(path)) =
                    (oldest_oid, newest_oid, repo_path)
                {
                    return commands::load_commit_range_diff(path, oldest, newest);
                }
                return Task::none();
            }

            // ── Regular click: single commit, set anchor ──────────────────────
            let repo_path = state.active_tab().repo_path.clone();
            let commit_info = state
                .active_tab()
                .commits
                .get(index)
                .map(|c| (c.oid.clone(), c.short_oid().to_string()));

            let tab = state.active_tab_mut();
            tab.anchor_commit_index = Some(index);
            tab.selected_commits.clear();
            tab.selected_commit = Some(index);
            tab.show_commit_detail = true;
            // Clear previous diff state immediately for snappy feedback.
            tab.commit_files.clear();
            tab.selected_diff = None;
            tab.selected_file_index = None;
            tab.diff_scroll_offset = 0.0;
            tab.selected_commit_file_indices.clear();
            tab.multi_file_diffs.clear();
            tab.commit_range_diffs.clear();
            // Exit the blame overlay — clicking a different commit means the
            // user wants to see that commit's diff, not the previous blame.
            tab.blame_path = None;
            tab.blame_lines.clear();
            tab.blame_scroll = 0.0;

            // Close any open file preview.
            clear_preview!(state);

            // Load just the file list (instant — no line parsing).
            if let (Some(path), Some((oid, short_oid))) = (repo_path, commit_info) {
                let tab = state.active_tab_mut();
                tab.status_message = Some(format!("Loading files for {short_oid}…"));
                tab.selected_commit_oid = Some(oid.clone());
                commands::load_commit_file_list(path, oid)
            } else {
                Task::none()
            }
        }

        Message::CommitFileListLoaded(result) => {
            match result {
                Ok(files) => {
                    let file_count = files.len();
                    let tab = state.active_tab_mut();
                    tab.commit_files = files;
                    tab.status_message = Some(format!("{file_count} file(s) changed."));

                    // Auto-select the first file and load its diff.
                    if file_count > 0 {
                        let first_file = &tab.commit_files[0];
                        let file_path = first_file.display_path().to_string();
                        tab.selected_file_index = Some(0);
                        tab.is_loading_file_diff = true;

                        if let (Some(repo_path), Some(oid)) =
                            (tab.repo_path.clone(), tab.selected_commit_oid.clone())
                        {
                            return commands::load_single_file_diff(repo_path, oid, file_path);
                        }
                    }
                }
                Err(e) => {
                    let tab = state.active_tab_mut();
                    tab.commit_files.clear();
                    tab.error_message = Some(format!("Failed to load commit files: {e}"));
                    tab.status_message = None;
                }
            }
            Task::none()
        }

        Message::SingleFileDiffLoaded(result) => {
            let tab = state.active_tab_mut();
            tab.is_loading_file_diff = false;
            match result {
                Ok(diff) => {
                    tab.selected_diff = Some(diff);
                    tab.diff_scroll_offset = 0.0;
                    // Clear multi-file state now that the single-file diff is
                    // ready.  Doing this here (instead of on click) avoids a
                    // widget-tree restructure that causes the file list to blink.
                    tab.multi_file_diffs.clear();
                    tab.commit_range_diffs.clear();
                    // Close any open file preview.
                    clear_preview!(state);
                }
                Err(e) => {
                    tab.selected_diff = None;
                    tab.error_message = Some(format!("Failed to load file diff: {e}"));
                }
            }
            Task::none()
        }

        Message::CommitMessageChanged(msg) => set_field!(state, commit_message, msg),

        Message::AiAgentPicked(agent) => {
            use gitkraft_hub::agent_watch::HarnessKind;
            use gitkraft_hub::assistant::Agent;
            match agent {
                // A new provider has other models: start from its default.
                Agent::Provider(p) => state.ai_choice.pick_preset(&p),
                Agent::Harness(HarnessKind::Builtin) => {
                    state.ai_choice.harness = None;
                    state.ai_choice.harness_model = None;
                }
                Agent::Harness(h) => state.ai_choice.pick_harness(h.name(), None),
            }
            save_ai_choice(state);
            Task::none()
        }
        Message::AiSignIn => {
            state.active_tab_mut().status_message =
                Some("Asking GitHub for a sign-in code…".into());
            Task::perform(
                async {
                    let http =
                        gitkraft_platforms::ReqwestClient::new().map_err(|e| e.to_string())?;
                    gitkraft_hub::copilot::start(&gitkraft_platforms::DynClient::new(http)).await
                },
                Message::AiDeviceCode,
            )
        }
        Message::AiDeviceCode(Err(e)) => {
            state.active_tab_mut().error_message = Some(format!("Sign-in failed: {e}"));
            Task::none()
        }
        Message::AiDeviceCode(Ok(device)) => {
            let _ = gitkraft_hub::browser::open(&device.verification_uri);
            state.active_tab_mut().status_message = Some(format!(
                "Enter {} on {} (code copied)",
                device.user_code, device.verification_uri
            ));
            let copy = iced::clipboard::write::<Message>(device.user_code.clone());
            let wait = device.clone();
            state.ai_device = Some(device);
            let poll = Task::perform(
                async move {
                    let http =
                        gitkraft_platforms::ReqwestClient::new().map_err(|e| e.to_string())?;
                    let client = gitkraft_platforms::DynClient::new(http);
                    let mut every = wait.interval;
                    let deadline =
                        std::time::Instant::now() + std::time::Duration::from_secs(wait.expires_in);
                    while std::time::Instant::now() < deadline {
                        tokio::time::sleep(std::time::Duration::from_secs(every)).await;
                        match gitkraft_hub::copilot::poll(&client, &wait.device_code).await? {
                            gitkraft_hub::copilot::Poll::Pending => {}
                            gitkraft_hub::copilot::Poll::SlowDown(n) => every = n.max(every + 5),
                            gitkraft_hub::copilot::Poll::Done(t) => return Ok(t),
                        }
                    }
                    Err("the code expired: sign in again".to_string())
                },
                Message::AiSignedIn,
            );
            Task::batch([copy, poll])
        }
        Message::AiSignedIn(result) => {
            state.ai_device = None;
            let copilot = gitkraft_hub::ai::Preset::parse("copilot");
            let tab = state.active_tab_mut();
            match (result, copilot) {
                (Ok(token), Some(p)) => match p.save_key(&token) {
                    Ok(()) => {
                        tab.error_message = None;
                        tab.status_message = Some("Signed in to GitHub Copilot".into());
                        return Task::done(Message::AiDiscover);
                    }
                    Err(e) => tab.error_message = Some(format!("Could not save the sign-in: {e}")),
                },
                (Err(e), _) => tab.error_message = Some(format!("Sign-in failed: {e}")),
                _ => {}
            }
            Task::none()
        }
        Message::AiGetKey => {
            let p = current_preset(&state.ai_choice);
            let tab = state.active_tab_mut();
            if p.is_local() {
                tab.status_message = Some(format!("{} runs here: no key needed", p.label));
            } else if let Err(e) = gitkraft_hub::browser::open(p.key_url) {
                tab.error_message = Some(format!("Could not open {}: {e}", p.key_url));
            } else {
                tab.status_message = Some(format!(
                    "Make a {} key in the browser, paste it here and Save key",
                    p.label
                ));
            }
            Task::none()
        }
        Message::AiDiscover => {
            if state.ai_discovering {
                return Task::none();
            }
            state.ai_discovering = true;
            Task::perform(
                async {
                    let Ok(http) = gitkraft_platforms::ReqwestClient::new() else {
                        return Vec::new();
                    };
                    let client = gitkraft_platforms::DynClient::new(http);
                    tokio::task::spawn_blocking(move || {
                        futures::executor::block_on(gitkraft_hub::ai::discover(client))
                    })
                    .await
                    .unwrap_or_default()
                },
                Message::AiDiscovered,
            )
        }
        Message::AiDiscovered(found) => {
            state.ai_discovering = false;
            // Nothing chosen yet: start with the first provider that is set up.
            if state.ai_choice.provider.is_none()
                && state.ai_choice.base_url.is_none()
                && let Some(p) = found
                    .iter()
                    .find_map(|f| gitkraft_hub::ai::Preset::of_url(&f.base_url))
            {
                state.ai_choice.pick_preset(&p);
                save_ai_choice(state);
            }
            state.ai_found = Some(found.clone());
            Task::none()
        }
        Message::AiModelPicked(p, base, model) => {
            state.ai_choice.provider = Some(p.name().to_string());
            state.ai_choice.base_url = Some(base.clone());
            let preset = current_preset(&state.ai_choice);
            state.ai_choice.set_model(&preset, &model);
            save_ai_choice(state);
            Task::none()
        }
        Message::AiModelInput(m) | Message::AiDefaultModel(m) => {
            if state.ai_choice.harness.is_some() {
                state.ai_choice.harness_model = (!m.trim().is_empty()).then(|| m.clone());
                save_ai_choice(state);
                return Task::none();
            }
            let preset = current_preset(&state.ai_choice);
            state.ai_choice.set_model(&preset, &m);
            save_ai_choice(state);
            Task::none()
        }
        Message::AiKeyInput(k) => {
            state.ai_key_input = k.clone();
            Task::none()
        }
        Message::AiSaveKey => {
            let key = std::mem::take(&mut state.ai_key_input);
            let provider = current_preset(&state.ai_choice);
            let tab = state.active_tab_mut();
            match provider.save_key(&key) {
                Ok(()) => {
                    tab.error_message = None;
                    tab.status_message = Some(format!("{provider} key saved in the keyring"));
                    return Task::done(Message::AiDiscover);
                }
                Err(e) => tab.error_message = Some(format!("Could not save the key: {e}")),
            }
            Task::none()
        }

        Message::DraftCommitMessage => {
            let tab = state.active_tab_mut();
            let Some(path) = tab.repo_path.clone() else {
                return Task::none();
            };
            if tab.staged_changes.is_empty() {
                tab.error_message =
                    Some("Stage files first: the draft describes what is staged".into());
                return Task::none();
            }
            tab.status_message = Some("Asking the AI for a commit message…".into());
            Task::perform(
                async move {
                    let llm =
                        tokio::task::spawn_blocking(gitkraft_hub::assistant::assistant_default)
                            .await
                            .map_err(|e| e.to_string())?
                            .map_err(|e| e.to_string())?;
                    let global = gitkraft_hub::commit_ai::global_dir();
                    gitkraft_hub::commit_ai::draft(&llm, &path, global.as_deref())
                        .await
                        .map(|s| (s.message, s.warnings))
                },
                Message::CommitDrafted,
            )
        }

        Message::CommitDrafted(result) => {
            let tab = state.active_tab_mut();
            match result {
                Ok((message, warnings)) => {
                    let (subject, body) = gitkraft_hub::commit_ai::split_message(&message);
                    tab.commit_message = subject;
                    tab.commit_body = body;
                    tab.error_message = None;
                    tab.status_message = Some(if warnings.is_empty() {
                        "Drafted: edit it, then commit.".into()
                    } else {
                        format!("Drafted, but: {}", warnings.join("; "))
                    });
                }
                Err(e) => {
                    tab.status_message = None;
                    tab.error_message = Some(format!("AI draft failed: {e}"));
                }
            }
            Task::none()
        }

        Message::CreateCommit => {
            let msg;
            let staged_empty;
            {
                let tab = state.active_tab();
                msg = if tab.commit_body.trim().is_empty() {
                    tab.commit_message.trim().to_string()
                } else {
                    format!(
                        "{}\n\n{}",
                        tab.commit_message.trim(),
                        tab.commit_body.trim()
                    )
                };
                staged_empty = tab.staged_changes.is_empty();
            }
            if msg.is_empty() || staged_empty {
                return Task::none();
            }
            with_repo!(state, loading, "Creating commit…".into(), |repo_path| {
                commands::create_commit(repo_path, msg)
            })
        }

        Message::CommitCreated(result) => {
            state.active_tab_mut().is_loading = false;
            match result {
                Ok(()) => {
                    {
                        let tab = state.active_tab_mut();
                        tab.commit_message.clear();
                        tab.commit_body.clear();
                        tab.status_message = Some("Commit created.".into());
                    }
                    state.refresh_active_tab()
                }
                Err(e) => {
                    let tab = state.active_tab_mut();
                    tab.error_message = Some(format!("Commit failed: {e}"));
                    tab.status_message = None;
                    Task::none()
                }
            }
        }

        Message::DiffFileWithWorkingTree(oid, file_path) => {
            let label = file_path
                .rsplit('/')
                .next()
                .unwrap_or(&file_path)
                .to_string();
            with_repo!(
                state,
                dismiss,
                format!("Comparing {label} with working tree…"),
                |repo_path| commands::diff_file_with_working_tree(repo_path, oid, file_path)
            )
        }

        Message::DiffWithWorkingTreeLoaded(result) => {
            match result {
                Ok(diff) => {
                    let tab = state.active_tab_mut();
                    tab.selected_diff = Some(diff);
                    tab.diff_scroll_offset = 0.0;
                    tab.status_message = Some("Showing diff against working tree".into());
                    // Close any open file preview.
                    clear_preview!(state);
                }
                Err(e) => {
                    state.active_tab_mut().status_message = Some(format!("⚠ {e}"));
                }
            }
            Task::none()
        }

        Message::DiffMultiWithWorkingTree(oid, file_paths) => {
            state.active_tab_mut().context_menu = None;
            if let Some(path) = state.active_tab().repo_path.clone() {
                let count = file_paths.len();
                state.active_tab_mut().is_loading_file_diff = true;
                state.active_tab_mut().diff_scroll_offset = 0.0;
                state.active_tab_mut().status_message =
                    Some(format!("Comparing {count} files with working tree…"));
                commands::load_multi_file_commit_vs_workdir(path, oid.clone(), file_paths.clone())
            } else {
                Task::none()
            }
        }

        Message::CheckoutFileAtCommit(oid, file_path) => {
            let label = file_path
                .rsplit('/')
                .next()
                .unwrap_or(&file_path)
                .to_string();
            with_repo!(
                state,
                dismiss,
                format!("Restoring '{label}'…"),
                |repo_path| {
                    commands::checkout_file_at_commit(repo_path, oid.clone(), file_path.clone())
                }
            )
        }

        Message::CheckoutMultiFilesAtCommit(oid, file_paths) => {
            let count = file_paths.len();
            with_repo!(
                state,
                dismiss,
                format!("Restoring {count} files…"),
                |repo_path| {
                    commands::checkout_multi_files_at_commit(
                        repo_path,
                        oid.clone(),
                        file_paths.clone(),
                    )
                }
            )
        }

        Message::CherryPickCommits(oids) => {
            let count = oids.len();
            with_repo!(
                state,
                dismiss,
                format!("Cherry-picking {count} commit(s)…"),
                |repo_path| commands::cherry_pick_commits(repo_path, oids)
            )
        }

        Message::RevertCommits(oids) => {
            let count = oids.len();
            with_repo!(
                state,
                dismiss,
                format!("Reverting {count} commit(s)…"),
                |repo_path| commands::revert_commits(repo_path, oids)
            )
        }

        Message::CommitRangeDiffLoaded(result) => {
            let tab = state.active_tab_mut();
            tab.is_loading_file_diff = false;
            match result {
                Ok(diffs) => {
                    tab.commit_range_diffs = diffs;
                    tab.diff_scroll_offset = 0.0;
                    let count = tab.selected_commits.len();
                    tab.status_message = Some(format!("Showing combined diff for {count} commits"));
                }
                Err(e) => {
                    tab.commit_range_diffs.clear();
                    tab.error_message = Some(format!("Range diff failed: {e}"));
                }
            }
            Task::none()
        }

        _ => Task::none(),
    }
}

/// Writes the picked model; a failure is shown instead of lost.
fn save_ai_choice(state: &mut GitKraft) {
    if let Err(e) = state.ai_choice.save() {
        state.active_tab_mut().error_message = Some(format!("Could not save the AI model: {e}"));
    }
}

/// The preset the saved choice points at (by endpoint, else by dialect).
pub(crate) fn current_preset(choice: &gitkraft_hub::ai::AiChoice) -> gitkraft_hub::ai::Preset {
    use gitkraft_hub::ai::Preset;
    choice
        .base_url
        .as_deref()
        .and_then(Preset::of_url)
        .or_else(|| choice.provider.as_deref().and_then(Preset::parse))
        .unwrap_or(Preset::ALL[0])
}
