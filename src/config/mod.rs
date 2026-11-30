pub mod global;
pub mod name;
pub mod repo;
pub mod template;
pub mod workspace;

use anyhow::{Context, Result};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Held while a lifecycle mutation of one Workspace runs; dropping it releases the lock.
#[derive(Debug)]
pub struct WorkspaceLock {
    _file: std::fs::File,
}

/// Serializes name/directory/branch reservations across CLI and Daemon processes.
#[derive(Debug)]
pub struct WorkspaceAllocationLock {
    _file: std::fs::File,
}

/// Another zootree process (CLI or Daemon) holds the Workspace lock. Callers
/// that need to tell this apart from other failures downcast to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceBusy {
    pub workspace: String,
}

impl std::fmt::Display for WorkspaceBusy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "workspace '{}' is being modified by another zootree process; try again when it finishes",
            self.workspace
        )
    }
}

impl std::error::Error for WorkspaceBusy {}

pub struct ConfigManager {
    pub base_dir: PathBuf,
}

impl ConfigManager {
    pub fn new() -> Result<Self> {
        let home_dir =
            dirs::home_dir().ok_or_else(|| anyhow::anyhow!("cannot find home directory"))?;
        let home_dir = if home_dir.is_absolute() {
            home_dir
        } else {
            std::env::current_dir()?.join(home_dir)
        };
        let base_dir = home_dir.join(".config").join("zootree");
        Ok(Self { base_dir })
    }

    pub fn with_base_dir(base_dir: PathBuf) -> Self {
        Self { base_dir }
    }

    pub fn ensure_dirs(&self) -> Result<()> {
        let dirs = [
            "repos",
            "layouts",
            "templates",
            "workspaces/pending",
            "workspaces/in_progress",
            "workspaces/archived/done",
            "workspaces/archived/canceled",
            "logs",
        ];
        for d in dirs {
            std::fs::create_dir_all(self.base_dir.join(d))?;
        }
        Ok(())
    }

    pub fn global_config_path(&self) -> PathBuf {
        self.base_dir.join("config.toml")
    }

    pub fn read_global_config_source(&self) -> Result<Option<Vec<u8>>> {
        let path = self.global_config_path();
        match std::fs::read(&path) {
            Ok(content) => Ok(Some(content)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error)
                .with_context(|| format!("failed to read global config {}", path.display())),
        }
    }

    pub fn ensure_global_config_file(&self) -> Result<PathBuf> {
        std::fs::create_dir_all(&self.base_dir).with_context(|| {
            format!(
                "failed to create config directory {}",
                self.base_dir.display()
            )
        })?;
        let path = self.global_config_path();
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .with_context(|| format!("failed to create global config {}", path.display()))?;
        Ok(path)
    }

    pub fn parse_global_config_file(&self) -> Result<global::GlobalConfig> {
        let path = self.global_config_path();
        let content = std::fs::read_to_string(&path)
            .with_context(|| format!("failed to read global config {}", path.display()))?;
        toml::from_str(&content)
            .with_context(|| format!("failed to parse global config {}", path.display()))
    }

    pub fn load_global_config(&self) -> Result<global::GlobalConfig> {
        let path = self.global_config_path();
        if path.exists() {
            self.parse_global_config_file()
        } else {
            Ok(global::GlobalConfig::default())
        }
    }

    pub fn save_global_config(&self, config: &global::GlobalConfig) -> Result<()> {
        let path = self.global_config_path();
        let content = toml::to_string_pretty(config)?;
        std::fs::write(path, content)?;
        Ok(())
    }

    pub fn repos_dir(&self) -> PathBuf {
        self.base_dir.join("repos")
    }

    pub fn repo_config_path(&self, name: &str) -> Result<PathBuf> {
        name::validate_config_name("repo", name)?;
        Ok(self.repos_dir().join(format!("{}.toml", name)))
    }

    pub fn load_repo_config(&self, name: &str) -> Result<repo::RepoConfig> {
        let path = self.repo_config_path(name)?;
        let content = std::fs::read_to_string(&path)?;
        Ok(toml::from_str(&content)?)
    }

    pub fn save_repo_config(&self, name: &str, config: &repo::RepoConfig) -> Result<()> {
        let path = self.repo_config_path(name)?;
        let content = toml::to_string_pretty(config)?;
        std::fs::write(path, content)?;
        Ok(())
    }

    pub fn list_repos(&self) -> Result<Vec<String>> {
        let dir = self.repos_dir();
        let mut names = Vec::new();
        if dir.exists() {
            for entry in std::fs::read_dir(dir)? {
                let entry = entry?;
                if let Some(name) = entry.path().file_stem() {
                    if entry.path().extension().is_some_and(|e| e == "toml") {
                        names.push(name.to_string_lossy().into_owned());
                    }
                }
            }
        }
        names.sort();
        Ok(names)
    }

    pub fn remove_repo_config(&self, name: &str) -> Result<()> {
        let path = self.repo_config_path(name)?;
        std::fs::remove_file(path)?;
        Ok(())
    }

    fn workspace_status_dir(&self, status: &workspace::WorkspaceStatus) -> PathBuf {
        match status {
            workspace::WorkspaceStatus::Pending => self.base_dir.join("workspaces/pending"),
            workspace::WorkspaceStatus::InProgress => self.base_dir.join("workspaces/in_progress"),
            workspace::WorkspaceStatus::Done => self.base_dir.join("workspaces/archived/done"),
            workspace::WorkspaceStatus::Canceled => {
                self.base_dir.join("workspaces/archived/canceled")
            }
        }
    }

    fn workspace_config_path(
        &self,
        status: &workspace::WorkspaceStatus,
        name: &str,
    ) -> Result<PathBuf> {
        name::validate_config_name("workspace", name)?;
        Ok(self
            .workspace_status_dir(status)
            .join(format!("{}.toml", name)))
    }

    /// Writes a Workspace configuration atomically so concurrent readers never
    /// observe a truncated file.
    pub fn save_workspace(
        &self,
        status: &workspace::WorkspaceStatus,
        config: &workspace::WorkspaceConfig,
    ) -> Result<()> {
        self.save_workspace_atomic(status, config)
    }

    /// Takes the cross-process lock that serializes lifecycle mutations of one
    /// Workspace. Fails immediately, naming the situation, when another zootree
    /// process (CLI or Daemon) already holds it. The lock is released when the
    /// returned guard is dropped, including when the holder crashes.
    pub fn lock_workspace(&self, name: &str) -> Result<WorkspaceLock> {
        name::validate_config_name("workspace", name)?;
        let dir = self.base_dir.join("workspaces").join(".locks");
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{name}.lock"));
        let mut options = std::fs::OpenOptions::new();
        options.create(true).truncate(false).write(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options
            .open(&path)
            .with_context(|| format!("failed to open workspace lock {}", path.display()))?;
        match file.try_lock() {
            Ok(()) => Ok(WorkspaceLock { _file: file }),
            Err(std::fs::TryLockError::WouldBlock) => Err(WorkspaceBusy {
                workspace: name.to_string(),
            }
            .into()),
            Err(std::fs::TryLockError::Error(error)) => {
                Err(error).with_context(|| format!("failed to lock workspace {}", path.display()))
            }
        }
    }

    pub fn lock_workspace_allocation(&self) -> Result<WorkspaceAllocationLock> {
        let dir = self.base_dir.join("workspaces").join(".locks");
        std::fs::create_dir_all(&dir)?;
        let mut options = std::fs::OpenOptions::new();
        options.create(true).truncate(false).write(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(dir.join(".allocation.lock"))?;
        file.lock().context("failed to lock workspace allocation")?;
        Ok(WorkspaceAllocationLock { _file: file })
    }

    /// Like [`Self::lock_workspace`], but keeps retrying for up to `wait`
    /// while another process holds the lock. For short critical sections that
    /// must not be skipped (persisting terminal state after an activation).
    pub fn lock_workspace_for(
        &self,
        name: &str,
        wait: std::time::Duration,
    ) -> Result<WorkspaceLock> {
        let deadline = std::time::Instant::now() + wait;
        loop {
            match self.lock_workspace(name) {
                Err(error)
                    if error.downcast_ref::<WorkspaceBusy>().is_some()
                        && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                other => return other,
            }
        }
    }

    pub(crate) fn save_workspace_atomic(
        &self,
        status: &workspace::WorkspaceStatus,
        config: &workspace::WorkspaceConfig,
    ) -> Result<()> {
        let path = self.workspace_config_path(status, &config.name)?;
        let content = toml::to_string_pretty(config)?;
        let file_name = path
            .file_name()
            .ok_or_else(|| anyhow::anyhow!("workspace config path has no file name"))?
            .to_string_lossy();
        let suffix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let temporary_path = path.with_file_name(format!(
            ".{file_name}.{}.{}.tmp",
            std::process::id(),
            suffix
        ));

        let write_result = (|| -> Result<()> {
            let mut temporary_file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary_path)
                .with_context(|| {
                    format!(
                        "failed to create temporary workspace config {}",
                        temporary_path.display()
                    )
                })?;
            temporary_file
                .write_all(content.as_bytes())
                .with_context(|| {
                    format!(
                        "failed to write temporary workspace config {}",
                        temporary_path.display()
                    )
                })?;
            temporary_file.sync_all().with_context(|| {
                format!(
                    "failed to sync temporary workspace config {}",
                    temporary_path.display()
                )
            })?;
            std::fs::rename(&temporary_path, &path).with_context(|| {
                format!(
                    "failed to replace workspace config {} atomically",
                    path.display()
                )
            })?;
            Ok(())
        })();

        if let Err(error) = write_result {
            return match std::fs::remove_file(&temporary_path) {
                Ok(()) => Err(error),
                Err(cleanup_error) if cleanup_error.kind() == std::io::ErrorKind::NotFound => {
                    Err(error)
                }
                Err(cleanup_error) => Err(anyhow::anyhow!(
                    "{error:#}; additionally failed to remove temporary workspace config {}: {cleanup_error}",
                    temporary_path.display()
                )),
            };
        }

        Ok(())
    }

    pub fn load_workspace(
        &self,
        name: &str,
    ) -> Result<(workspace::WorkspaceStatus, workspace::WorkspaceConfig)> {
        let (status, path) = self.locate_workspace_config(name)?;
        let content = std::fs::read_to_string(&path)?;
        let config: workspace::WorkspaceConfig = toml::from_str(&content)?;
        Ok((status, config))
    }

    /// Locate a Workspace configuration without parsing it, so a malformed
    /// one can still be found and repaired.
    pub fn locate_workspace_config(
        &self,
        name: &str,
    ) -> Result<(workspace::WorkspaceStatus, PathBuf)> {
        name::validate_config_name("workspace", name)?;
        use workspace::WorkspaceStatus::*;
        for status in [Pending, InProgress, Done, Canceled] {
            let path = self.workspace_config_path(&status, name)?;
            if path.exists() {
                return Ok((status, path));
            }
        }
        anyhow::bail!("workspace '{}' not found", name)
    }

    /// Check that a hand-edited Workspace configuration still parses and
    /// names the workspace it is stored for. Only these two things are checked.
    pub fn check_edited_workspace_config(&self, name: &str, path: &Path) -> Result<()> {
        let content = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read workspace config {}", path.display()))?;
        let config: workspace::WorkspaceConfig = toml::from_str(&content)
            .with_context(|| format!("failed to parse workspace config {}", path.display()))?;
        if config.name != name {
            anyhow::bail!(
                "workspace config {} has name '{}' but must be '{}'",
                path.display(),
                config.name,
                name
            );
        }
        Ok(())
    }

    pub fn move_workspace(
        &self,
        name: &str,
        from: &workspace::WorkspaceStatus,
        to: &workspace::WorkspaceStatus,
    ) -> Result<()> {
        let from_path = self.workspace_config_path(from, name)?;
        let to_path = self.workspace_config_path(to, name)?;
        std::fs::rename(from_path, to_path)?;
        Ok(())
    }

    pub fn list_workspaces(
        &self,
        status: Option<&[workspace::WorkspaceStatus]>,
    ) -> Result<Vec<workspace::WorkspaceConfig>> {
        Ok(self
            .list_workspaces_with_status(status)?
            .into_iter()
            .map(|entry| entry.config)
            .collect())
    }

    pub fn list_workspaces_with_status(
        &self,
        status: Option<&[workspace::WorkspaceStatus]>,
    ) -> Result<Vec<workspace::WorkspaceWithStatus>> {
        use workspace::WorkspaceStatus::*;
        let statuses = match status {
            Some(s) => s.to_vec(),
            None => vec![Pending, InProgress, Done, Canceled],
        };
        let mut workspaces = Vec::new();
        for s in statuses {
            let dir = self.workspace_status_dir(&s);
            let mut status_workspaces = Vec::new();
            if dir.exists() {
                for entry in std::fs::read_dir(&dir)? {
                    let entry = entry?;
                    let path = entry.path();
                    if path.extension().is_some_and(|e| e == "toml") {
                        let content = std::fs::read_to_string(&path).with_context(|| {
                            format!("failed to read workspace config {}", path.display())
                        })?;
                        let config = toml::from_str(&content).with_context(|| {
                            format!("failed to parse workspace config {}", path.display())
                        })?;
                        status_workspaces.push(workspace::WorkspaceWithStatus {
                            status: s.clone(),
                            config,
                        });
                    }
                }
            }
            status_workspaces.sort_by(|a, b| a.config.name.cmp(&b.config.name));
            workspaces.extend(status_workspaces);
        }
        Ok(workspaces)
    }

    pub fn delete_workspace_config(
        &self,
        name: &str,
        status: &workspace::WorkspaceStatus,
    ) -> Result<()> {
        let path = self.workspace_config_path(status, name)?;
        std::fs::remove_file(path)?;
        Ok(())
    }

    fn templates_dir(&self) -> PathBuf {
        self.base_dir.join("templates")
    }

    fn template_config_path(&self, name: &str) -> Result<PathBuf> {
        name::validate_config_name("template", name)?;
        Ok(self.templates_dir().join(format!("{}.toml", name)))
    }

    pub fn load_template(&self, name: &str) -> Result<template::TemplateConfig> {
        let path = self.template_config_path(name)?;
        let content = std::fs::read_to_string(&path)?;
        Ok(toml::from_str(&content)?)
    }

    pub fn save_template(&self, name: &str, config: &template::TemplateConfig) -> Result<()> {
        let path = self.template_config_path(name)?;
        let content = toml::to_string_pretty(config)?;
        std::fs::write(path, content)?;
        Ok(())
    }

    pub fn list_templates(&self) -> Result<Vec<String>> {
        let dir = self.templates_dir();
        let mut names = Vec::new();
        if dir.exists() {
            for entry in std::fs::read_dir(dir)? {
                let entry = entry?;
                if let Some(name) = entry.path().file_stem() {
                    if entry.path().extension().is_some_and(|e| e == "toml") {
                        names.push(name.to_string_lossy().into_owned());
                    }
                }
            }
        }
        names.sort();
        Ok(names)
    }
}
