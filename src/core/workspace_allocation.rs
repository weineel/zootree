//! Shared, read-only occupancy checks for create previews, persistence and start.
//! Callers serialize allocation and persistence with ConfigManager's allocation lock.

use crate::config::workspace::WorkspaceStatus;
use crate::config::ConfigManager;
use crate::core::git::GitOps;
use crate::runner::CommandRunner;
use anyhow::{Context, Result};
use std::path::Path;

pub fn path_occupied(path: &Path) -> Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e).with_context(|| format!("cannot inspect path '{}'", path.display())),
    }
}

fn same_path(left: &str, right: &str) -> bool {
    let left = shellexpand::tilde(left);
    let right = shellexpand::tilde(right);
    let canonical =
        |p: &str| std::fs::canonicalize(p).unwrap_or_else(|_| Path::new(p).to_path_buf());
    canonical(&left) == canonical(&right)
}

/// Checks exact local refs; a failed Git query is never treated as absence.
pub fn branch_conflict<R: CommandRunner>(
    runner: &R,
    name: &str,
    branch: &str,
    repo: &str,
    path: &str,
) -> Result<Option<String>> {
    let git = GitOps::new(runner);
    if !git.branch_exists(path, branch).with_context(|| {
        format!("cannot check workspace '{name}', repo '{repo}', branch '{branch}'")
    })? {
        return Ok(None);
    }
    let worktrees = git.worktrees(path).with_context(|| {
        format!("cannot inspect worktrees for repo '{repo}', branch '{branch}'")
    })?;
    let usage = worktrees
        .iter()
        .filter(|w| w.branch.as_deref() == Some(branch))
        .map(|w| w.path.as_str())
        .collect::<Vec<_>>();
    let usage = if usage.is_empty() {
        "not used by a worktree".to_string()
    } else {
        format!("used by worktree(s): {}", usage.join(", "))
    };
    Ok(Some(format!(
        "workspace '{name}': branch '{branch}' already exists in repo '{repo}' ({usage}); use an unoccupied branch; for a pending workspace run `zootree edit {name}` to change branch"
    )))
}

/// Includes branch reservations in pending/in-progress configurations, even
/// before their Git branches exist. `exclude` is the workspace being started.
pub fn reserved_branch_conflict(
    mgr: &ConfigManager,
    name: &str,
    branch: &str,
    repos: &[(String, String)],
    exclude: Option<&str>,
) -> Result<Option<String>> {
    for saved in mgr.list_workspaces_with_status(Some(&[
        WorkspaceStatus::Pending,
        WorkspaceStatus::InProgress,
    ]))? {
        let workspace = saved.config;
        if Some(workspace.name.as_str()) == exclude || workspace.branch != branch {
            continue;
        }
        for entry in &workspace.repos {
            for (repo, path) in repos {
                let shared = if entry.name == *repo {
                    true
                } else {
                    let config = mgr.load_repo_config(&entry.name)?;
                    same_path(&config.path, path)
                };
                if shared {
                    return Ok(Some(format!(
                        "workspace '{name}': branch '{branch}' in repo '{repo}' is reserved by workspace '{}'; use an unoccupied branch; for a pending workspace run `zootree edit {name}` to change branch",
                        workspace.name
                    )));
                }
            }
        }
    }
    Ok(None)
}

pub fn workspace_conflict<R: CommandRunner>(
    mgr: &ConfigManager,
    runner: &R,
    name: &str,
    branch: &str,
    workspace_dir: &str,
    repos: &[(String, String)],
) -> Result<Option<String>> {
    for workspace in mgr.list_workspaces(None::<&[WorkspaceStatus]>)? {
        if workspace.name == name {
            return Ok(Some(format!("workspace name '{name}' already exists")));
        }
        if same_path(&workspace.workspace_dir, workspace_dir) {
            return Ok(Some(format!(
                "workspace '{name}': directory '{workspace_dir}' is reserved by workspace '{}'",
                workspace.name
            )));
        }
    }
    let expanded = shellexpand::tilde(workspace_dir);
    if path_occupied(Path::new(expanded.as_ref()))? {
        return Ok(Some(format!(
            "workspace '{name}': directory '{workspace_dir}' already exists"
        )));
    }
    if let Some(conflict) = reserved_branch_conflict(mgr, name, branch, repos, None)? {
        return Ok(Some(conflict));
    }
    for (repo, path) in repos {
        if let Some(conflict) = branch_conflict(runner, name, branch, repo, path)? {
            return Ok(Some(conflict));
        }
    }
    Ok(None)
}
