//! Recovery data is saved before Git can remove a worktree registration.

use crate::config::workspace::{Event, WorkspaceConfig, WorkspaceStatus};
use crate::config::ConfigManager;
use crate::core::git::GitOps;
use crate::runner::CommandRunner;
use crate::service::cleanup::{present, resolved, validate_cleanup_root};
use crate::service::lifecycle::{CancelChange, UncommittedConfirmationRequired};
use crate::service::RequestContext;
use anyhow::{bail, Context, Result};
use chrono::{DateTime, Local, Utc};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

const CLEANUP_EVENT: &str = "cleanup_started";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CleanupRecovery {
    pub expected_created_at: Option<String>,
    pub expected_plan_id: Option<String>,
    /// Exact failed remove path from the previous operation, for older Zootree.
    pub legacy_path: Option<String>,
    pub legacy_gitdir: Option<String>,
}

impl CleanupRecovery {
    pub(crate) fn legacy_witness(&self) -> Result<Option<(&str, &str)>> {
        match (self.legacy_path.as_deref(), self.legacy_gitdir.as_deref()) {
            (None, None) => Ok(None),
            (Some(path), Some(gitdir)) if Path::new(path).is_absolute() && Path::new(gitdir).is_absolute() =>
                Ok(Some((path, gitdir))),
            _ => bail!("legacy cleanup requires the exact failed removal path and Git directory from the previous diagnostics"),
        }
    }
}

#[derive(Debug)]
pub struct CleanupPending {
    pub id: Option<String>,
    pub operation: &'static str,
}

impl std::fmt::Display for CleanupPending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "workspace cleanup is incomplete; use '{} --continue-cleanup' to continue cleanup",
            self.operation
        )
    }
}
impl std::error::Error for CleanupPending {}

#[derive(Debug, Serialize, Deserialize)]
struct Witness {
    directory: String,
    gitdir: PathBuf,
    head: Option<String>,
    authorized_changes: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Removal {
    pub name: String,
    pub source: String,
    force: bool,
    #[serde(default)]
    approval: Option<String>,
    directory: Option<String>,
    witness: Option<Witness>,
    backup: Option<PathBuf>,
}

impl Removal {
    pub fn new(name: &str, source: String, force: bool) -> Self {
        Self {
            name: name.into(),
            source,
            force,
            approval: None,
            directory: None,
            witness: None,
            backup: None,
        }
    }

    pub fn with_approval(mut self, approval: Option<String>) -> Self {
        self.approval = approval;
        self
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct Plan {
    id: String,
    members: Vec<String>,
    operation: String,
    root: PathBuf,
    directory: String,
    removals: Vec<Removal>,
}

#[derive(PartialEq, Eq)]
pub(crate) struct CleanupSnapshot {
    root: Option<String>,
    paths: Vec<(String, Option<String>)>,
}

impl CleanupSnapshot {
    fn read(workspace: &WorkspaceConfig, root: &Path) -> Result<Self> {
        let paths = workspace
            .repos
            .iter()
            .map(|repo| {
                let path = worktree_path(root, &repo.name)?;
                Ok((
                    repo.name.clone(),
                    present(&path)?.then(|| identity(&path)).transpose()?,
                ))
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            root: present(root)?.then(|| identity(root)).transpose()?,
            paths,
        })
    }
}

pub(crate) enum Continuation {
    New,
    Finished,
    Recheck(Vec<String>),
}

pub(crate) struct Cleanup<'a, R: CommandRunner> {
    pub manager: &'a ConfigManager,
    pub ctx: &'a RequestContext<'a>,
    pub git: &'a GitOps<'a, R>,
    pub operation: &'static str,
    pub confirmed_changes: &'a [CancelChange],
}

impl<R: CommandRunner> Cleanup<'_, R> {
    pub fn begin(
        &self,
        workspace: &mut WorkspaceConfig,
        root: &Path,
        mut removals: Vec<Removal>,
        legacy: Option<(&str, &str)>,
        residues: &[String],
        preflight: Option<&CleanupSnapshot>,
    ) -> Result<()> {
        let current = CleanupSnapshot::read(workspace, root)?;
        if preflight.is_some_and(|snapshot| *snapshot != current) {
            bail!("workspace directories changed after preflight; existing files were retained");
        }
        if !validate_cleanup_root(self.manager, root)? {
            if legacy.is_some() {
                bail!("legacy cleanup path no longer exists");
            }
            return Ok(());
        }
        self.check_omitted_paths(workspace, root, &removals)?;
        let mut previous = load_plan(workspace)?;
        let mut matched_legacy_path = legacy.is_none();
        for removal in &mut removals {
            let path = worktree_path(root, &removal.name)?;
            if !present(&path)? {
                continue;
            }
            removal.directory = current
                .paths
                .iter()
                .find(|(name, _)| name == &removal.name)
                .and_then(|(_, proof)| proof.clone());
            if removal.directory.as_ref() != Some(&identity(&path)?) {
                bail!("worktree '{}' changed after preflight", path.display());
            }
            if residues.contains(&removal.name) {
                let original = previous
                    .as_mut()
                    .and_then(|plan| {
                        plan.removals
                            .iter_mut()
                            .find(|repo| repo.name == removal.name)
                    })
                    .context("missing cleanup record for this worktree")?;
                let mut witness = original
                    .witness
                    .take()
                    .context("missing worktree identity")?;
                verify_witness(&path, &witness)?;
                if resolved(Path::new(&original.source)) != resolved(Path::new(&removal.source))
                    || self.registered(removal, &path)?
                    || present(&witness.gitdir)?
                {
                    bail!("worktree '{}' changed before cleanup", path.display());
                }
                witness.head = self.branch_head(workspace, removal).ok();
                removal.witness = Some(witness);
                continue;
            }
            let legacy_residue =
                legacy.filter(|(old, _)| resolved(Path::new(old)) == resolved(&path));
            if let Some(gitdir) = linked_gitdir(&path)? {
                let common = resolved(Path::new(&self.git.common_dir(&removal.source)?));
                if gitdir.parent() != Some(common.join("worktrees").as_path()) {
                    bail!(
                        "worktree '{}' points outside its registered source",
                        path.display()
                    );
                }
                let registered = self.registered(removal, &path)?;
                if let Some((_, previous_gitdir)) = legacy_residue {
                    if resolved(Path::new(previous_gitdir)) != gitdir
                        || registered
                        || present(&gitdir)?
                    {
                        bail!(
                            "legacy cleanup path '{}' is not a worktree residue",
                            path.display()
                        );
                    }
                    verify_legacy_identity(workspace, &path, &removal.name)?;
                    matched_legacy_path = true;
                } else if !registered || !present(&gitdir)? {
                    bail!(
                        "cannot confirm worktree ownership at '{}'; existing files were retained",
                        path.display()
                    );
                }
                let authorized_changes = if removal.force && legacy_residue.is_none() {
                    let actual = self.git.uncommitted_fingerprint(
                        path.to_str().context("non-UTF-8 worktree path")?,
                    )?;
                    if removal.approval.is_some() && actual.is_some() && actual != removal.approval
                    {
                        bail!(
                            "confirmed changes in '{}' changed; review them before cleaning",
                            path.display()
                        );
                    }
                    actual
                } else {
                    None
                };
                removal.witness = Some(Witness {
                    directory: identity(&path)?,
                    gitdir,
                    head: self.branch_head(workspace, removal).ok(),
                    authorized_changes,
                });
            } else if legacy_residue.is_some() {
                bail!(
                    "legacy cleanup path '{}' has no linked worktree marker",
                    path.display()
                );
            } else if legacy.is_some() || Path::new(&removal.source).join(".git").exists() {
                bail!("cannot establish the ownership of '{}'", path.display());
            }
        }
        if !matched_legacy_path {
            bail!("the previous cleanup path does not match a Workspace repository");
        }
        if let Some(previous) = previous {
            for removal in previous
                .removals
                .into_iter()
                .filter(|repo| repo.backup.is_some())
            {
                if workspace.repos.iter().any(|repo| repo.name == removal.name)
                    && !removals.iter().any(|repo| repo.name == removal.name)
                    && !present(&worktree_path(root, &removal.name)?)?
                {
                    removals.push(removal);
                }
            }
        }
        let mut plan = Plan {
            id: format!("{:032x}", rand::random::<u128>()),
            members: workspace
                .repos
                .iter()
                .map(|repo| repo.name.clone())
                .collect(),
            operation: self.operation.into(),
            root: root.to_owned(),
            directory: current
                .root
                .context("workspace root changed after preflight")?,
            removals,
        };
        if plan.removals.iter().any(|repo| repo.witness.is_some()) {
            save_plan(self.manager, workspace, &plan)?;
        }
        self.execute(
            workspace,
            &mut plan,
            legacy.is_some() || !residues.is_empty(),
        )
    }

    /// Changed tasks go through normal preflight. Verified residues are
    /// considered absent for integration and carried forward for backup.
    pub fn continue_saved(
        &self,
        workspace: &mut WorkspaceConfig,
        root: &Path,
        recovery: Option<&CleanupRecovery>,
    ) -> Result<Continuation> {
        let legacy = recovery
            .map(CleanupRecovery::legacy_witness)
            .transpose()?
            .flatten();
        if legacy.is_some() && recovery.is_some_and(|r| r.expected_created_at.is_none()) {
            bail!("legacy cleanup requires the previous Workspace identity");
        }
        if let Some(expected) = recovery.and_then(|r| r.expected_created_at.as_deref()) {
            if expected != workspace.created_at {
                bail!("workspace changed; refresh before continuing cleanup");
            }
        }
        let Some(mut plan) = load_plan(workspace)? else {
            if recovery.is_some() && legacy.is_none() {
                bail!("no saved cleanup for this Workspace");
            }
            return Ok(Continuation::New);
        };
        if let Some(expected) = recovery.and_then(|r| r.expected_plan_id.as_deref()) {
            if plan.id != expected {
                bail!("cleanup record changed; refresh before continuing");
            }
        }
        if plan.operation != self.operation {
            bail!(
                "workspace cleanup belongs to '{}'; continue that operation first",
                plan.operation
            );
        }
        if root != plan.root {
            bail!("workspace directory changed; refresh before continuing cleanup");
        }
        self.validate_root(&plan)?;
        if let Some(residues) = self.changed_plan(workspace, &plan)? {
            if recovery.is_some() {
                bail!(
                    "workspace repositories changed; run '{}' again for a fresh preflight",
                    self.operation
                );
            }
            return Ok(Continuation::Recheck(residues));
        }
        if recovery.is_none() {
            return Err(CleanupPending {
                operation: self.operation,
                id: Some(plan.id.clone()),
            }
            .into());
        }
        self.execute(workspace, &mut plan, true)?;
        Ok(Continuation::Finished)
    }

    fn changed_plan(
        &self,
        workspace: &WorkspaceConfig,
        plan: &Plan,
    ) -> Result<Option<Vec<String>>> {
        let mut changed = plan
            .members
            .iter()
            .map(String::as_str)
            .ne(workspace.repos.iter().map(|repo| repo.name.as_str()));
        let mut residues = Vec::new();
        for entry in &workspace.repos {
            if !plan
                .removals
                .iter()
                .any(|repo| repo.name == entry.name && repo.witness.is_some())
                && present(&worktree_path(&plan.root, &entry.name)?)?
            {
                changed = true;
            }
        }
        for removal in &plan.removals {
            let path = worktree_path(&plan.root, &removal.name)?;
            let Some(witness) = &removal.witness else {
                continue;
            };
            if let Some(head) = &witness.head {
                changed |= self.branch_head(workspace, removal)? != *head;
            }
            if !present(&path)? {
                continue;
            }
            if self.registered(removal, &path)? {
                changed |= identity(&path)? != witness.directory
                    || linked_gitdir(&path)?.as_ref() != Some(&witness.gitdir);
            } else {
                verify_witness(&path, witness)?;
                if present(&witness.gitdir)?
                    || !workspace.repos.iter().any(|repo| repo.name == removal.name)
                {
                    bail!(
                        "worktree metadata changed for '{}'; existing files were retained",
                        path.display()
                    );
                }
                residues.push(removal.name.clone());
            }
        }
        Ok(changed.then_some(residues))
    }

    pub fn check_ownership(
        &self,
        workspace: &WorkspaceConfig,
        root: &Path,
        residues: &[String],
    ) -> Result<CleanupSnapshot> {
        let snapshot = CleanupSnapshot::read(workspace, root)?;
        if !validate_cleanup_root(self.manager, root)? {
            return Ok(snapshot);
        }
        for repo in workspace
            .repos
            .iter()
            .filter(|repo| !residues.contains(&repo.name))
        {
            let path = worktree_path(root, &repo.name)?;
            if !present(&path)? {
                continue;
            }
            let source = self.manager.load_repo_config(&repo.name)?;
            let removal = Removal::new(
                &repo.name,
                shellexpand::tilde(&source.path).into_owned(),
                false,
            );
            if let Some(gitdir) = linked_gitdir(&path)? {
                self.check_registered(&removal, &path, &gitdir)?;
            } else if Path::new(&removal.source).join(".git").exists() {
                bail!("cannot establish the ownership of '{}'", path.display());
            }
        }
        if snapshot != CleanupSnapshot::read(workspace, root)? {
            bail!("workspace directories changed during preflight; existing files were retained");
        }
        Ok(snapshot)
    }

    fn check_registered(&self, removal: &Removal, path: &Path, gitdir: &Path) -> Result<()> {
        let common = resolved(Path::new(&self.git.common_dir(&removal.source)?)).join("worktrees");
        if gitdir.parent() != Some(common.as_path())
            || !self.registered(removal, path)?
            || !present(gitdir)?
        {
            bail!(
                "cannot confirm worktree ownership at '{}'; existing files were retained",
                path.display()
            );
        }
        Ok(())
    }

    fn check_omitted_paths(
        &self,
        workspace: &WorkspaceConfig,
        root: &Path,
        removals: &[Removal],
    ) -> Result<()> {
        for entry in &workspace.repos {
            if !removals.iter().any(|repo| repo.name == entry.name)
                && present(&worktree_path(root, &entry.name)?)?
            {
                bail!(
                    "workspace repository '{}' appeared after preflight; its files were retained",
                    entry.name
                );
            }
        }
        Ok(())
    }

    fn execute(
        &self,
        workspace: &mut WorkspaceConfig,
        plan: &mut Plan,
        resumed: bool,
    ) -> Result<()> {
        let tracked = plan.removals.iter().any(|repo| repo.witness.is_some());
        self.execute_inner(workspace, plan, resumed)
            .map_err(|err| {
                if tracked
                    && err.downcast_ref::<crate::runner::Canceled>().is_none()
                    && err
                        .downcast_ref::<UncommittedConfirmationRequired>()
                        .is_none()
                {
                    err.context(CleanupPending {
                        operation: self.operation,
                        id: Some(plan.id.clone()),
                    })
                } else {
                    err
                }
            })?;
        workspace
            .events
            .retain(|event| event.action != CLEANUP_EVENT);
        Ok(())
    }

    fn execute_inner(
        &self,
        workspace: &mut WorkspaceConfig,
        plan: &mut Plan,
        resumed: bool,
    ) -> Result<()> {
        self.validate_root(plan)?;
        if plan
            .members
            .iter()
            .map(String::as_str)
            .ne(workspace.repos.iter().map(|repo| repo.name.as_str()))
        {
            bail!("workspace repository membership changed; run a fresh preflight");
        }
        self.check_omitted_paths(workspace, &plan.root, &plan.removals)?;
        // Check every remaining repository before touching the first one.
        if resumed {
            let mut changes_to_confirm = Vec::new();
            let mut update_plan = false;
            for removal in &mut plan.removals {
                let path = worktree_path(&plan.root, &removal.name)?;
                let current = self.manager.load_repo_config(&removal.name)?;
                let source = shellexpand::tilde(&current.path);
                if resolved(Path::new(source.as_ref())) != resolved(Path::new(&removal.source))
                    || !workspace.repos.iter().any(|repo| repo.name == removal.name)
                {
                    bail!(
                        "workspace repository '{}' changed; existing files were retained",
                        removal.name
                    );
                }
                let registered = removal.witness.is_some()
                    && present(&path)?
                    && self.registered(removal, &path)?;
                let head_matches = removal
                    .witness
                    .as_ref()
                    .and_then(|proof| proof.head.as_ref())
                    .map(|head| {
                        self.branch_head(workspace, removal)
                            .map(|actual| actual == *head)
                    })
                    .transpose()?;
                if let Some(witness) = &mut removal.witness {
                    if head_matches == Some(false) {
                        bail!(
                            "workspace branch for '{}' changed; run a fresh preflight",
                            removal.name
                        );
                    }
                    if present(&path)? {
                        verify_witness(&path, witness)?;
                        if registered {
                            let changes = self.git.uncommitted_fingerprint(
                                path.to_str().context("non-UTF-8 worktree path")?,
                            )?;
                            if let Some(fingerprint) = changes.filter(|actual| {
                                Some(actual) != witness.authorized_changes.as_ref()
                            }) {
                                if self.operation != "cancel" {
                                    bail!("uncommitted changes in '{}' changed; resolve them before continuing cleanup", path.display());
                                }
                                let change = CancelChange {
                                    repo: removal.name.clone(),
                                    fingerprint,
                                };
                                if self.confirmed_changes.contains(&change) {
                                    witness.authorized_changes = Some(change.fingerprint);
                                    removal.force = true;
                                    update_plan = true;
                                } else {
                                    changes_to_confirm.push(change);
                                }
                            }
                        } else if present(&witness.gitdir)? {
                            bail!(
                                "worktree metadata changed for '{}'; existing files were retained",
                                path.display()
                            );
                        }
                    } else if let Some(backup) = &removal.backup {
                        validate_backup(&plan.root, backup, &removal.name)?;
                        verify_witness_at(backup, &path, witness)?;
                    }
                } else if present(&path)? {
                    bail!(
                        "cannot confirm ownership of '{}'; existing files were retained",
                        path.display()
                    );
                }
            }
            if !changes_to_confirm.is_empty() {
                return Err(UncommittedConfirmationRequired {
                    repos: changes_to_confirm
                        .iter()
                        .map(|change| change.repo.clone())
                        .collect(),
                    changes: Some(changes_to_confirm),
                }
                .into());
            }
            if update_plan {
                save_plan(self.manager, workspace, plan)?;
            }
        }
        for index in 0..plan.removals.len() {
            let removal = &plan.removals[index];
            let path = worktree_path(&plan.root, &removal.name)?;
            if !present(&path)? {
                if let Some(backup) = &removal.backup {
                    self.show_backup(backup);
                } else if resumed && removal.witness.is_some() && self.registered(removal, &path)? {
                    bail!("worktree '{}' is missing but still registered; refresh its Git metadata before continuing cleanup", path.display());
                }
                continue;
            }
            self.validate_root(plan)?;
            if let Some(witness) = &removal.witness {
                verify_witness(&path, witness)?;
                if resumed && !self.registered(removal, &path)? {
                    if present(&witness.gitdir)? {
                        bail!(
                            "worktree metadata changed for '{}'; existing files were retained",
                            path.display()
                        );
                    }
                    let backup = match &removal.backup {
                        Some(backup) => backup.clone(),
                        None => reserve_backup(&plan.root, &removal.name)?,
                    };
                    validate_backup(&plan.root, &backup, &removal.name)?;
                    if present(&backup)? {
                        bail!("backup path already exists: '{}'", backup.display());
                    }
                    plan.removals[index].backup = Some(backup.clone());
                    save_plan(self.manager, workspace, plan)?;
                    fs::rename(&path, &backup).with_context(|| {
                        format!("move '{}' to '{}'", path.display(), backup.display())
                    })?;
                    self.show_backup(&backup);
                    continue;
                }
                if removal.force {
                    let changes = self.git.uncommitted_fingerprint(
                        path.to_str().context("non-UTF-8 worktree path")?,
                    )?;
                    if changes.is_some() && changes != witness.authorized_changes {
                        bail!("uncommitted changes in '{}' changed; resolve them before continuing cleanup", path.display());
                    }
                }
            }
            if let Some(witness) = &removal.witness {
                verify_witness(&path, witness)?;
            }
            self.git.worktree_remove(
                &removal.source,
                path.to_str().context("non-UTF-8 worktree path")?,
                removal.force,
            )?;
        }
        if self.validate_root(plan)? {
            self.remove_root(plan)?;
        }
        Ok(())
    }

    fn remove_root(&self, plan: &Plan) -> Result<()> {
        for entry in fs::read_dir(&plan.root)? {
            let entry = entry?;
            let path = entry.path();
            if let Some(name) = entry.file_name().to_str() {
                if plan
                    .members
                    .iter()
                    .any(|member| member.eq_ignore_ascii_case(name))
                {
                    let removed = plan.removals.iter().find(|repo| repo.name == name);
                    // Git removes a real linked worktree entirely. A matching
                    // non-Git directory from a successful runner can remain.
                    let safe = removed
                        .filter(|repo| repo.witness.is_none())
                        .and_then(|repo| repo.directory.as_deref())
                        .is_some_and(|proof| identity(&path).is_ok_and(|actual| actual == proof));
                    if !safe || linked_gitdir(&path)?.is_some() {
                        bail!("worktree '{}' appeared before removing the workspace directory; its files were retained", name);
                    }
                }
            }
            if entry.file_type()?.is_dir() {
                fs::remove_dir_all(&path)?;
            } else {
                fs::remove_file(&path)?;
            }
        }
        // A worktree created after the directory scan remains on disk.
        fs::remove_dir(&plan.root).context("failed to remove workspace directory")?;
        Ok(())
    }

    fn validate_root(&self, plan: &Plan) -> Result<bool> {
        let exists = validate_cleanup_root(self.manager, &plan.root)?;
        if exists && identity(&plan.root)? != plan.directory {
            bail!("workspace directory changed; existing files were retained");
        }
        Ok(exists)
    }

    fn registered(&self, removal: &Removal, path: &Path) -> Result<bool> {
        let expected = resolved(path);
        Ok(self
            .git
            .worktrees(&removal.source)?
            .iter()
            .any(|tree| resolved(Path::new(&tree.path)) == expected))
    }

    fn branch_head(&self, workspace: &WorkspaceConfig, removal: &Removal) -> Result<String> {
        self.git
            .revision(&removal.source, &format!("refs/heads/{}", workspace.branch))
    }

    fn show_backup(&self, path: &Path) {
        self.ctx.step(format!("Backup: {}", path.display()));
    }
}

fn worktree_path(root: &Path, name: &str) -> Result<PathBuf> {
    crate::config::name::validate_config_name("repository", name)?;
    Ok(root.join(name))
}

// Older Zootree did not store an inode at removal time. A freshly
// replaced directory or marker is distinguishable from its original creation.
fn verify_legacy_identity(workspace: &WorkspaceConfig, path: &Path, repo: &str) -> Result<()> {
    let created = DateTime::parse_from_rfc3339(&workspace.created_at)?;
    let added = format!("repo={repo},");
    let installed = workspace
        .events
        .iter()
        .rev()
        .find(|event| {
            matches!(event.action.as_str(), "started" | "reopened")
                || (event.action == "repo_added"
                    && event
                        .detail
                        .as_deref()
                        .is_some_and(|detail| detail.starts_with(&added)))
        })
        .context("legacy worktree has no recorded creation event")?;
    let installed = DateTime::parse_from_rfc3339(&installed.timestamp)?;
    let root = path
        .parent()
        .context("legacy worktree has no workspace root")?;
    let root_birth = DateTime::<Utc>::from(
        fs::symlink_metadata(root)?
            .created()
            .context("cannot verify original creation time of legacy workspace")?,
    );
    for entry in [path.to_owned(), path.join(".git")] {
        let birth = DateTime::<Utc>::from(
            fs::symlink_metadata(&entry)?
                .created()
                .context("cannot verify original creation time of legacy worktree")?,
        );
        if birth < created || birth < root_birth || birth > installed {
            bail!(
                "legacy worktree '{}' has been replaced; its files were retained",
                path.display()
            );
        }
    }
    Ok(())
}

fn identity(path: &Path) -> Result<String> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() {
        bail!("expected a directory at '{}'", path.display());
    }
    let created = metadata.created().ok();
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(format!("{}:{}:{created:?}", metadata.dev(), metadata.ino()))
    }
    #[cfg(not(unix))]
    Ok(format!(
        "{:?}",
        created.context("directory identity is unavailable")?
    ))
}

fn linked_gitdir(path: &Path) -> Result<Option<PathBuf>> {
    read_gitdir(path, path)
}

fn read_gitdir(path: &Path, original: &Path) -> Result<Option<PathBuf>> {
    let marker = path.join(".git");
    if !present(&marker)? {
        return Ok(None);
    }
    if !fs::symlink_metadata(&marker)?.is_file() {
        bail!(
            "expected linked worktree metadata at '{}'",
            marker.display()
        );
    }
    let text = fs::read_to_string(&marker)?;
    let entry = text
        .trim()
        .strip_prefix("gitdir: ")
        .context("invalid linked worktree marker")?;
    Ok(Some(resolved(&original.join(entry))))
}

fn verify_witness(path: &Path, witness: &Witness) -> Result<()> {
    verify_witness_at(path, path, witness)
}

fn verify_witness_at(path: &Path, original: &Path, witness: &Witness) -> Result<()> {
    if identity(path)? != witness.directory
        || read_gitdir(path, original)?.is_some_and(|marker| marker != witness.gitdir)
    {
        bail!(
            "worktree directory '{}' changed; existing files were retained",
            path.display()
        );
    }
    Ok(())
}

fn reserve_backup(root: &Path, name: &str) -> Result<PathBuf> {
    let parent = root.parent().context("workspace directory has no parent")?;
    let backups = parent.join(".zootree-recovery");
    if !present(&backups)? {
        if let Err(error) = private_dir(&backups) {
            if error.kind() != std::io::ErrorKind::AlreadyExists {
                return Err(error.into());
            }
        }
    }
    present(&backups)?;
    let leaf = backups.join(format!(
        "{}-{:016x}",
        root.file_name().unwrap_or_default().to_string_lossy(),
        rand::random::<u64>()
    ));
    private_dir(&leaf)?;
    Ok(leaf.join(name))
}

fn validate_backup(root: &Path, backup: &Path, repo: &str) -> Result<()> {
    let base = root
        .parent()
        .context("workspace directory has no parent")?
        .join(".zootree-recovery");
    let leaf = backup.parent().context("backup has no parent directory")?;
    if leaf.parent() != Some(base.as_path())
        || backup.file_name() != Some(repo.as_ref())
        || !present(&base)?
        || !present(leaf)?
        || !leaf.is_dir()
    {
        bail!("backup directory changed: '{}'", backup.display());
    }
    Ok(())
}

fn private_dir(path: &Path) -> std::io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

fn load_plan(workspace: &WorkspaceConfig) -> Result<Option<Plan>> {
    workspace
        .events
        .iter()
        .rev()
        .find(|event| event.action == CLEANUP_EVENT)
        .map(|event| {
            Ok(serde_json::from_str(
                event
                    .detail
                    .as_deref()
                    .context("missing cleanup progress")?,
            )?)
        })
        .transpose()
}

fn save_plan(manager: &ConfigManager, workspace: &mut WorkspaceConfig, plan: &Plan) -> Result<()> {
    workspace
        .events
        .retain(|event| event.action != CLEANUP_EVENT);
    workspace.events.push(Event {
        action: CLEANUP_EVENT.into(),
        timestamp: Local::now().to_rfc3339(),
        detail: Some(serde_json::to_string(plan)?),
    });
    manager.save_workspace(&WorkspaceStatus::InProgress, workspace)
}

pub(crate) fn pending_cleanup(workspace: &WorkspaceConfig) -> Option<(String, String)> {
    load_plan(workspace)
        .ok()
        .flatten()
        .map(|plan| (plan.operation, plan.id))
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CleanupProcess {
    pub pid: u32,
    pub command: String,
}

#[derive(Debug)]
pub struct CleanupProcesses(pub Vec<CleanupProcess>);

impl std::fmt::Display for CleanupProcesses {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "processes are using the workspace directory")
    }
}
impl std::error::Error for CleanupProcesses {}

pub(crate) fn notice_processes<R: CommandRunner>(
    runner: &R,
    ctx: &RequestContext<'_>,
    workspace: &WorkspaceConfig,
    root: &Path,
    approved: Option<&[CleanupProcess]>,
) -> Result<()> {
    if !root.is_dir()
        || (pending_cleanup(workspace).is_none()
            && !workspace
                .repos
                .iter()
                .any(|repo| root.join(&repo.name).join(".git").is_file()))
    {
        return Ok(());
    }
    let output = runner.run(&crate::runner::CommandSpec {
        program: "lsof".into(),
        args: ["-nP", "-a", "-d", "cwd", "-Fpcn"]
            .map(str::to_string)
            .into(),
        cwd: None,
        env: Default::default(),
        env_remove: Vec::new(),
    });
    // lsof is optional. On some hosts it needs extra permissions to list
    // other users' processes; only report the positive matches available.
    let Ok(output) = output else { return Ok(()) };
    let canonical = resolved(root);
    let mut pid = None;
    let mut command = "";
    let mut processes = Vec::new();
    let output_text = String::from_utf8_lossy(&output.stdout);
    for line in output_text.lines() {
        match line.as_bytes().first() {
            Some(b'p') => {
                pid = line[1..]
                    .parse::<u32>()
                    .ok()
                    .filter(|pid| *pid != std::process::id());
                command = "";
            }
            Some(b'c') => command = &line[1..],
            Some(b'n') if !command.is_empty() && command != "lsof" => {
                let current_dir = Path::new(&line[1..]);
                if let Some(pid) = pid.filter(|_| {
                    current_dir.starts_with(root) || current_dir.starts_with(&canonical)
                }) {
                    processes.push(CleanupProcess {
                        pid,
                        command: command.into(),
                    });
                }
            }
            _ => {}
        }
    }
    processes.sort();
    processes.dedup();
    if let Some(approved) = approved {
        if processes.iter().any(|process| !approved.contains(process)) {
            return Err(CleanupProcesses(processes).into());
        }
    } else if !processes.is_empty() {
        for process in processes {
            ctx.warn(format!(
                "process {} (PID {}) is using the workspace directory",
                process.command, process.pid
            ));
        }
    }
    Ok(())
}
