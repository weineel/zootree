use crate::cli::remote::{self, DaemonClient, ExecOptions};
use crate::cli::workspace::CliEventSink;
use crate::config::workspace::{WorkspaceConfig, WorkspaceStatus};
use crate::config::ConfigManager;
use crate::runner::RealRunner;
use crate::service::cleanup::{cleanup_archived_workspace, CleanupRequest};
use crate::service::lifecycle::UncommittedConfirmationRequired;
use crate::service::prune::{archived_workspaces, prune_workspaces, PruneRequest, PruneTarget};
use crate::service::{EnvSnapshot, EventSink, RequestContext, ServiceEvent};
use crate::tui;
use anyhow::Result;
use clap::Args;

#[derive(Args)]
pub struct PruneArgs {
    #[arg(long, help = "Prune all archived workspaces without prompting")]
    pub all: bool,
}

pub fn handle_prune(args: &PruneArgs) -> Result<()> {
    let config_mgr = ConfigManager::new()?;

    let archived = archived_workspaces(&config_mgr)?;
    // With nothing archived the service reports it; no prompt is needed.
    let request = if args.all || archived.is_empty() {
        PruneRequest {
            all: true,
            targets: Vec::new(),
        }
    } else {
        let names: Vec<String> = archived
            .iter()
            .map(|(s, w)| format!("{} ({:?})", w.name, s))
            .collect();
        let selected = tui::select_multi("Select workspaces to prune", &names)?;
        PruneRequest {
            all: false,
            targets: selected
                .into_iter()
                .map(|i| PruneTarget {
                    name: archived[i].1.name.clone(),
                    status: archived[i].0.clone(),
                    expected_created_at: Some(archived[i].1.created_at.clone()),
                })
                .collect(),
        }
    };

    if let Some(daemon) =
        remote::connect(&config_mgr).filter(|daemon| daemon.supports_archived_workspace_cleanup)
    {
        if prune_through_daemon(&daemon, &archived, &request)? {
            return Ok(());
        }
    }

    let sink = PruneEventSink;
    let ctx = RequestContext::new(&sink, EnvSnapshot::capture());
    let selected = selected_workspaces(&archived, &request)?;
    if selected.is_empty() {
        prune_workspaces(&config_mgr, &ctx, &request)?;
        return Ok(());
    }
    for (status, workspace) in &selected {
        if retained_worktree(workspace)? {
            cleanup_archived_workspace(
                &config_mgr,
                &RealRunner,
                &ctx,
                &CleanupRequest {
                    name: workspace.name.clone(),
                    expected_created_at: Some(workspace.created_at.clone()),
                    confirmed_changes: Vec::new(),
                },
            )
            .map_err(cleanup_error)?;
        }
        prune_workspaces(
            &config_mgr,
            &ctx,
            &PruneRequest {
                all: false,
                targets: vec![PruneTarget {
                    name: workspace.name.clone(),
                    status: status.clone(),
                    expected_created_at: Some(workspace.created_at.clone()),
                }],
            },
        )?;
    }
    println!("{} workspace(s) pruned", selected.len());
    Ok(())
}

struct PruneEventSink;
impl EventSink for PruneEventSink {
    fn emit(&self, event: ServiceEvent) {
        if matches!(&event, ServiceEvent::Step(message) if is_prune_total(message)) {
            return;
        }
        CliEventSink.emit(event);
    }
}

fn retained_worktree(workspace: &WorkspaceConfig) -> Result<bool> {
    let root = shellexpand::tilde(&workspace.workspace_dir);
    for repo in &workspace.repos {
        match std::fs::symlink_metadata(std::path::Path::new(root.as_ref()).join(&repo.name)) {
            Ok(_) => return Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(false)
}

fn cleanup_error(error: anyhow::Error) -> anyhow::Error {
    let needs_confirmation = error
        .downcast_ref::<UncommittedConfirmationRequired>()
        .is_some()
        || error
            .downcast_ref::<remote::OperationFailure>()
            .is_some_and(|failure| failure.code == crate::daemon::error::CONFIRMATION_REQUIRED);
    if needs_confirmation {
        error.context("worktree has uncommitted changes; commit or save them before running prune again; the Workspace record and its files were retained")
    } else {
        error
    }
}

fn selected_workspaces<'a>(
    archived: &'a [(WorkspaceStatus, WorkspaceConfig)],
    request: &PruneRequest,
) -> Result<Vec<&'a (WorkspaceStatus, WorkspaceConfig)>> {
    if request.all {
        return Ok(archived.iter().collect());
    }
    request
        .targets
        .iter()
        .map(|target| {
            archived
                .iter()
                .find(|(status, workspace)| {
                    status == &target.status && workspace.name == target.name
                })
                .ok_or_else(|| anyhow::anyhow!("archived workspace '{}' not found", target.name))
        })
        .collect()
}

/// Prunes through the Daemon, one Operation per Workspace. Each prints its own
/// closing count, which is dropped; the total is printed once at the end, as
/// the local service does. `false`: the Daemon could not take the first
/// request, so everything still has to be done locally.
fn prune_through_daemon(
    daemon: &DaemonClient,
    archived: &[(WorkspaceStatus, WorkspaceConfig)],
    request: &PruneRequest,
) -> Result<bool> {
    if archived.is_empty() {
        println!("no archived workspaces to prune");
        return Ok(true);
    }
    let selected = selected_workspaces(archived, request)?;
    if selected.is_empty() {
        println!("nothing selected");
        return Ok(true);
    }
    let options = ExecOptions {
        skip_step: Some(is_prune_total),
        ..Default::default()
    };
    let mut accepted = false;
    for (index, (_, workspace)) in selected.iter().enumerate() {
        let name = &workspace.name;
        if retained_worktree(workspace)? {
            let cleaned = daemon.execute("POST", &format!("/workspaces/{name}/cleanup"),
                serde_json::json!({ "expected_created_at": workspace.created_at, "confirmed_changes": [] }), &options).map_err(cleanup_error)?;
            if cleaned.is_none() {
                if !accepted {
                    return Ok(false);
                }
                anyhow::bail!("lost the zootree daemon before cleaning '{name}'; retry prune after checking its state");
            }
            accepted = true;
        }
        let finished = daemon.execute(
            "DELETE",
            &format!("/workspaces/{name}"),
            serde_json::json!({ "expected_created_at": workspace.created_at }),
            &options,
        )?;
        if finished.is_none() {
            if !accepted {
                return Ok(false);
            }
            anyhow::bail!("lost the zootree daemon after pruning {index} workspace(s)");
        }
        accepted = true;
    }
    println!("{} workspace(s) pruned", selected.len());
    Ok(true)
}

fn is_prune_total(message: &str) -> bool {
    message.ends_with(" workspace(s) pruned")
        && message.chars().next().is_some_and(|c| c.is_ascii_digit())
}
