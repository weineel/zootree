//! Clean archived Workspace files without removing their recovery record.

use crate::config::workspace::WorkspaceStatus;
use crate::config::ConfigManager;
use crate::core::git::GitOps;
use crate::core::hook::{
    HookEngine, HookInvocation, HookOperation, HookStage, RepositoryHookContext,
};
use crate::runner::CommandRunner;
use crate::service::lifecycle::{
    close_terminal_environment_with, report_terminal_environment_warnings, require_name, run_hook,
    CancelChange, LifecycleOutcome, UncommittedConfirmationRequired,
};
use crate::service::{EnvRunner, RequestContext};
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CleanupRequest {
    pub name: String,
    pub expected_created_at: Option<String>,
    /// Only these exact uncommitted snapshots may be discarded.
    pub confirmed_changes: Vec<CancelChange>,
}

pub(crate) fn present(path: &Path) -> Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() {
                bail!("refusing to clean symlink '{}'", path.display());
            }
            Ok(true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn resolved(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let mut ancestor = absolute.clone();
    let mut missing = Vec::new();
    loop {
        if let Ok(mut resolved) = std::fs::canonicalize(&ancestor) {
            for component in missing.iter().rev() {
                resolved.push(component);
            }
            return resolved;
        }
        let Some(component) = ancestor.file_name() else {
            return absolute;
        };
        missing.push(component.to_os_string());
        ancestor.pop();
    }
}

pub(crate) fn validate_cleanup_root(config_mgr: &ConfigManager, root: &Path) -> Result<bool> {
    let exists = present(root)?;
    // Hand-edited Workspace paths cannot remove a Registered repository.
    let resolved_root = resolved(root);
    for name in config_mgr.list_repos()? {
        let repo = config_mgr.load_repo_config(&name)?;
        let source = PathBuf::from(shellexpand::tilde(&repo.path).into_owned());
        if resolved(&source).starts_with(&resolved_root) {
            bail!("workspace directory contains registered source repository '{name}'; refusing cleanup");
        }
    }
    Ok(exists)
}

struct Removal {
    name: String,
    source: String,
    path: String,
    exists: bool,
    target_branch: Option<String>,
    hooks: crate::config::global::HooksConfig,
}

fn check_changes<R: CommandRunner>(
    git: &GitOps<'_, R>,
    removals: &[Removal],
    approved: &[CancelChange],
) -> Result<Vec<CancelChange>> {
    let mut changes = Vec::new();
    for repo in removals.iter().filter(|repo| repo.exists) {
        if let Some(fingerprint) = git.uncommitted_fingerprint(&repo.path)? {
            changes.push(CancelChange {
                repo: repo.name.clone(),
                fingerprint,
            });
        }
    }
    if changes.iter().any(|changed| !approved.contains(changed)) {
        return Err(UncommittedConfirmationRequired {
            repos: changes.iter().map(|changed| changed.repo.clone()).collect(),
            changes: Some(changes),
        }
        .into());
    }
    Ok(changes)
}

pub fn cleanup_archived_workspace<R: CommandRunner>(
    config_mgr: &ConfigManager,
    runner: &R,
    ctx: &RequestContext<'_>,
    req: &CleanupRequest,
) -> Result<LifecycleOutcome> {
    require_name(&req.name)?;
    let _lock = config_mgr.lock_workspace(&req.name)?;
    let (status, workspace) = config_mgr.load_workspace(&req.name)?;
    if req
        .expected_created_at
        .as_ref()
        .is_some_and(|expected| expected != &workspace.created_at)
    {
        bail!("workspace '{}' changed; refresh before cleaning", req.name);
    }
    if !matches!(status, WorkspaceStatus::Done | WorkspaceStatus::Canceled) {
        bail!(
            "workspace '{}' is {}; only done or canceled workspaces can be cleaned",
            req.name,
            status.as_str()
        );
    }
    let root = PathBuf::from(shellexpand::tilde(&workspace.workspace_dir).into_owned());
    let root_exists = validate_cleanup_root(config_mgr, &root)?;
    let runner = EnvRunner::new(runner, &ctx.env);
    let output = |line: &crate::runner::OutputLine| ctx.log_line("git", line);
    let git = GitOps::with_output(&runner, &output);
    let global = config_mgr.load_global_config()?;
    let mut removals = Vec::new();
    for entry in &workspace.repos {
        if !crate::config::name::is_config_name(&entry.name) {
            bail!("invalid repository name {:?}", entry.name);
        }
        let path = root.join(&entry.name);
        let exists = present(&path)?;
        let repo = match config_mgr.load_repo_config(&entry.name) {
            Ok(repo) => repo,
            Err(_) if !exists => continue,
            Err(error) => {
                return Err(error).context(
                    "cannot clean an existing worktree without its repository registration",
                )
            }
        };
        let source = shellexpand::tilde(&repo.path).into_owned();
        if !exists && !Path::new(&source).exists() {
            continue;
        }
        let worktrees = git.worktrees(&source)?;
        let registered = worktrees
            .iter()
            .find(|worktree| resolved(Path::new(&worktree.path)) == resolved(&path));
        let Some(registered) = registered else {
            if exists {
                bail!(
                    "path '{}' is not a registered worktree of '{}'; refusing cleanup",
                    path.display(),
                    entry.name
                );
            }
            continue;
        };
        removals.push(Removal {
            name: entry.name.clone(),
            source,
            // Git cannot resolve an alias through an already missing root.
            // Use its recorded canonical path to remove the exact registration.
            path: registered.path.clone(),
            exists,
            target_branch: entry.target_branch.clone(),
            hooks: repo.hooks,
        });
    }
    check_changes(&git, &removals, &req.confirmed_changes)?;
    let hooks = HookEngine::new(&runner);
    // Validate all repositories and run all hooks before removing the first worktree.
    for repo in removals.iter().filter(|repo| repo.exists) {
        if let Some(invocation) = HookInvocation::for_repository(
            repo.hooks.pre_remove.as_ref(),
            global.hooks.pre_remove.as_ref(),
            HookStage::PreRemove,
            HookOperation::Cleanup,
            status.clone(),
            &workspace,
            RepositoryHookContext {
                name: &repo.name,
                source_dir: &repo.source,
                worktree_path: &repo.path,
                target_branch: repo.target_branch.as_deref(),
            },
        ) {
            run_hook(ctx, &hooks, &invocation, "pre_remove")?;
        }
    }
    let changes = check_changes(&git, &removals, &req.confirmed_changes)?;
    validate_cleanup_root(config_mgr, &root)?;
    for repo in &removals {
        present(Path::new(&repo.path))?;
        git.worktree_remove(
            &repo.source,
            &repo.path,
            !repo.exists || changes.iter().any(|change| change.repo == repo.name),
        )?;
    }
    if root_exists {
        // Recheck root type immediately before the recursive filesystem removal.
        validate_cleanup_root(config_mgr, &root)?;
        std::fs::remove_dir_all(&root)?;
        ctx.step(format!("  removed directory: {}", root.display()));
    }
    report_terminal_environment_warnings(
        ctx,
        &workspace.name,
        close_terminal_environment_with(config_mgr, &global, &workspace, &runner, &ctx.caller()),
    );
    ctx.step(format!(
        "workspace '{}' cleaned; archived configuration retained",
        req.name
    ));
    Ok(LifecycleOutcome {
        workspace: req.name.clone(),
        dry_run: false,
    })
}
