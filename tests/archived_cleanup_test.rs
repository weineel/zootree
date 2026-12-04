use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use zootree::config::global::{HookValue, MultiplexerConfig};
use zootree::config::repo::RepoConfig;
use zootree::config::workspace::{RepoEntry, WorkspaceConfig, WorkspaceStatus};
use zootree::config::ConfigManager;
use zootree::runner::{CommandRunner, CommandSpec, RealRunner};
use zootree::service::cleanup::{cleanup_archived_workspace, CleanupRequest};
use zootree::service::context::CollectingSink;
use zootree::service::lifecycle::{
    cancel_workspace, CancelRequest, UncommittedConfirmationRequired,
};
use zootree::service::prune::{prune_workspaces, PruneRequest, PruneTarget};
use zootree::service::repos::{remove_repo, RemoveRepoRequest};
use zootree::service::{EnvSnapshot, RequestContext};

// On macOS a concurrently spawning child briefly inherits other test threads'
// flock descriptors before exec. Keep these real-process lifecycle tests serial.
static REAL_GIT: std::sync::Mutex<()> = std::sync::Mutex::new(());

// Real Git and local test hooks; never invoke the user's terminal tools.
struct GitRunner;
impl CommandRunner for GitRunner {
    fn run(&self, spec: &CommandSpec) -> anyhow::Result<std::process::Output> {
        if spec.program == "git" || spec.program == "sh" {
            RealRunner.run(spec)
        } else {
            Ok(std::process::Output {
                status: std::process::ExitStatus::from_raw(0),
                stdout: Vec::new(),
                stderr: Vec::new(),
            })
        }
    }
    fn run_interactive(&self, _spec: &CommandSpec) -> anyhow::Result<std::process::ExitStatus> {
        panic!("archived cleanup must not attach to a terminal")
    }
}

struct CountingGitRunner(std::sync::Arc<std::sync::atomic::AtomicUsize>);
impl CommandRunner for CountingGitRunner {
    fn run(&self, spec: &CommandSpec) -> anyhow::Result<std::process::Output> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        GitRunner.run(spec)
    }
    fn run_interactive(&self, _spec: &CommandSpec) -> anyhow::Result<std::process::ExitStatus> {
        panic!("prune must not attach to a terminal")
    }
}

struct Fixture {
    _serial: std::sync::MutexGuard<'static, ()>,
    _tmp: tempfile::TempDir,
    mgr: ConfigManager,
    source: String,
    workspace: WorkspaceConfig,
}

fn git(path: &str, args: &[&str]) -> String {
    let output = RealRunner
        .run(&CommandSpec {
            program: "git".into(),
            args: [
                vec!["-C".into(), path.into()],
                args.iter().map(|arg| (*arg).into()).collect(),
            ]
            .concat(),
            cwd: None,
            env: Default::default(),
            env_remove: Vec::new(),
        })
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

impl Fixture {
    fn new() -> Self {
        let serial = REAL_GIT.lock().unwrap_or_else(|poison| poison.into_inner());
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join(".tmp");
        std::fs::create_dir_all(&base).unwrap();
        let tmp = tempfile::Builder::new()
            .prefix("r")
            .tempdir_in(base)
            .unwrap();
        let mgr = ConfigManager::with_base_dir(tmp.path().join(".config/zootree"));
        mgr.ensure_dirs().unwrap();
        let source = tmp.path().join("s");
        std::fs::create_dir(&source).unwrap();
        let source = source.to_string_lossy().into_owned();
        git(&source, &["init", "--initial-branch=main"]);
        std::fs::write(Path::new(&source).join("tracked"), "initial").unwrap();
        git(&source, &["add", "."]);
        git(
            &source,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.test",
                "commit",
                "-m",
                "initial",
            ],
        );
        mgr.save_repo_config(
            "repo",
            &RepoConfig {
                path: source.clone(),
                default_target_branch: Some("main".into()),
                copy_files: Vec::new(),
                hooks: Default::default(),
                lazygit: None,
            },
        )
        .unwrap();
        let workspace = WorkspaceConfig {
            name: "task".into(),
            title: "Task".into(),
            description: String::new(),
            branch: "zootree/task".into(),
            workspace_dir: tmp.path().join("w").to_string_lossy().into_owned(),
            created_at: "2026-12-04T00:00:00Z".into(),
            agent_cli: None,
            multiplexer: MultiplexerConfig::default(),
            multiplexer_state: Default::default(),
            repos: vec![RepoEntry {
                name: "repo".into(),
                target_branch: Some("main".into()),
            }],
            events: Vec::new(),
        };
        std::fs::create_dir(&workspace.workspace_dir).unwrap();
        git(
            &source,
            &[
                "worktree",
                "add",
                "-b",
                &workspace.branch,
                &format!("{}/repo", workspace.workspace_dir),
            ],
        );
        mgr.save_workspace(&WorkspaceStatus::Canceled, &workspace)
            .unwrap();
        Self {
            _serial: serial,
            _tmp: tmp,
            mgr,
            source,
            workspace,
        }
    }

    fn cleanup(
        &self,
        changes: Vec<zootree::service::lifecycle::CancelChange>,
    ) -> anyhow::Result<()> {
        let sink = CollectingSink::new();
        let ctx = RequestContext::new(&sink, EnvSnapshot::capture());
        cleanup_archived_workspace(
            &self.mgr,
            &GitRunner,
            &ctx,
            &CleanupRequest {
                name: self.workspace.name.clone(),
                expected_created_at: Some(self.workspace.created_at.clone()),
                confirmed_changes: changes,
            },
        )
        .map(|_| ())
    }

    fn prune(&self, expected: &str) -> anyhow::Result<()> {
        let sink = CollectingSink::new();
        let ctx = RequestContext::new(&sink, EnvSnapshot::capture());
        prune_workspaces(
            &self.mgr,
            &ctx,
            &PruneRequest {
                all: false,
                targets: vec![PruneTarget {
                    name: self.workspace.name.clone(),
                    status: WorkspaceStatus::Canceled,
                    expected_created_at: Some(expected.into()),
                }],
            },
        )
        .map(|_| ())
    }

    fn prune_cli(&self) -> std::process::Output {
        let bin = self._tmp.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::os::unix::fs::symlink("/usr/bin/true", bin.join("zellij")).unwrap();
        let path = std::env::var_os("PATH").unwrap();
        let path =
            std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&path))).unwrap();
        RealRunner
            .run(&CommandSpec {
                program: env!("CARGO_BIN_EXE_zootree").into(),
                args: vec!["prune".into(), "--all".into()],
                cwd: Some(self._tmp.path().to_string_lossy().into_owned()),
                env: [
                    (
                        "HOME".into(),
                        self._tmp.path().to_string_lossy().into_owned(),
                    ),
                    ("PATH".into(), path.to_string_lossy().into_owned()),
                ]
                .into_iter()
                .collect(),
                env_remove: vec![
                    "COMPLETE".into(),
                    "ZELLIJ".into(),
                    "ZELLIJ_SESSION_NAME".into(),
                ],
            })
            .unwrap()
    }
}

#[test]
fn prune_all_cleans_retained_worktrees_offline_and_through_the_daemon() {
    for online in [false, true] {
        for dirty in [false, true] {
            let fixture = Fixture::new();
            let tracked = Path::new(&fixture.workspace.workspace_dir).join("repo/tracked");
            if dirty {
                std::fs::write(&tracked, "saved for later").unwrap();
            }
            let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let daemon = online.then(|| {
                let mut options = zootree::daemon::DaemonOptions::new(fixture.mgr.base_dir.clone());
                let calls = calls.clone();
                options.runner = zootree::daemon::operations::RunnerFactory::new(move || {
                    Box::new(CountingGitRunner(calls.clone()))
                });
                zootree::daemon::start(options).unwrap()
            });
            let output = fixture.prune_cli();
            if let Some(daemon) = daemon {
                daemon.shutdown();
                daemon.join().unwrap();
            }
            assert_eq!(
                calls.load(std::sync::atomic::Ordering::SeqCst) > 0,
                online,
                "online prune must execute cleanup through the daemon"
            );
            assert_eq!(
                output.status.success(),
                !dirty,
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            if dirty {
                assert!(
                    String::from_utf8_lossy(&output.stdout).contains("commit or save")
                        || String::from_utf8_lossy(&output.stderr).contains("commit or save"),
                    "online={online}: stdout={} stderr={}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                );
                assert_eq!(
                    std::fs::read_to_string(&tracked).unwrap(),
                    "saved for later"
                );
                assert!(fixture.mgr.load_workspace("task").is_ok());
            } else {
                assert!(!Path::new(&fixture.workspace.workspace_dir).exists());
                assert!(fixture.mgr.load_workspace("task").is_err());
                assert!(!git(&fixture.source, &["worktree", "list", "--porcelain"])
                    .contains(&fixture.workspace.workspace_dir));
            }
            git(&fixture.source, &["rev-parse", "zootree/task"]);
            assert!(Path::new(&fixture.source).join("tracked").exists());
        }
    }
}

#[test]
fn cleanup_resolves_parent_aliases_for_missing_worktree_registrations() {
    let fixture = Fixture::new();
    let alias = fixture._tmp.path().join("alias");
    std::os::unix::fs::symlink(fixture._tmp.path(), &alias).unwrap();
    git(
        &fixture.source,
        &[
            "worktree",
            "remove",
            &format!("{}/repo", fixture.workspace.workspace_dir),
        ],
    );
    let mut workspace = fixture.workspace.clone();
    workspace.workspace_dir = alias.join("w").to_string_lossy().into_owned();
    git(
        &fixture.source,
        &[
            "worktree",
            "add",
            &format!("{}/repo", workspace.workspace_dir),
            &workspace.branch,
        ],
    );
    fixture
        .mgr
        .save_workspace(&WorkspaceStatus::Canceled, &workspace)
        .unwrap();
    std::fs::remove_dir_all(&fixture.workspace.workspace_dir).unwrap();
    fixture.cleanup(Vec::new()).unwrap();
    assert_eq!(
        git(&fixture.source, &["worktree", "list", "--porcelain"])
            .lines()
            .filter(|line| line.starts_with("worktree "))
            .count(),
        1
    );
    assert!(fixture.mgr.load_workspace("task").is_ok());
}

#[test]
fn canceled_retained_worktree_is_cleaned_before_record_is_deleted_and_branch_survives() {
    let fixture = Fixture::new();
    // Exercise the actual no-clean cancellation path, then clean its archived state.
    fixture
        .mgr
        .move_workspace(
            "task",
            &WorkspaceStatus::Canceled,
            &WorkspaceStatus::InProgress,
        )
        .unwrap();
    let sink = CollectingSink::new();
    let ctx = RequestContext::new(&sink, EnvSnapshot::capture());
    cancel_workspace(
        &fixture.mgr,
        &GitRunner,
        &ctx,
        &CancelRequest {
            name: "task".into(),
            no_clean: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(fixture
        .prune(&fixture.workspace.created_at)
        .unwrap_err()
        .to_string()
        .contains("retains worktree"));
    fixture.cleanup(Vec::new()).unwrap();
    assert!(!Path::new(&fixture.workspace.workspace_dir).exists());
    assert_eq!(
        fixture.mgr.load_workspace("task").unwrap().0,
        WorkspaceStatus::Canceled
    );
    assert!(!git(&fixture.source, &["worktree", "list", "--porcelain"])
        .contains(&fixture.workspace.workspace_dir));
    assert_eq!(
        git(&fixture.source, &["rev-parse", "zootree/task"]),
        git(&fixture.source, &["rev-parse", "main"])
    );
    fixture.cleanup(Vec::new()).unwrap(); // Restart-safe and idempotent.
    assert!(fixture
        .prune("another-task")
        .unwrap_err()
        .to_string()
        .contains("changed"));
    assert!(fixture.mgr.load_workspace("task").is_ok());
    fixture.prune(&fixture.workspace.created_at).unwrap();
    assert!(fixture.mgr.load_workspace("task").is_err());
    assert!(Path::new(&fixture.source).join("tracked").exists());
}

#[test]
fn dirty_cleanup_requires_exact_snapshot_and_rechecks_changes_after_hooks() {
    let fixture = Fixture::new();
    let tracked = Path::new(&fixture.workspace.workspace_dir).join("repo/tracked");
    std::fs::write(&tracked, "first").unwrap();
    let error = fixture.cleanup(Vec::new()).unwrap_err();
    let approved = error
        .downcast_ref::<UncommittedConfirmationRequired>()
        .unwrap()
        .changes
        .clone()
        .unwrap();
    assert!(fixture.mgr.load_workspace("task").is_ok());
    assert!(tracked.exists());
    std::fs::write(&tracked, "second").unwrap();
    let error = fixture.cleanup(approved).unwrap_err();
    let approved = error
        .downcast_ref::<UncommittedConfirmationRequired>()
        .unwrap()
        .changes
        .clone()
        .unwrap();
    let mut repo = fixture.mgr.load_repo_config("repo").unwrap();
    repo.hooks.pre_remove = Some(HookValue::Simple("test \"$ZOOTREE_OPERATION\" = cleanup && test \"$ZOOTREE_WORKSPACE_STATUS\" = canceled && printf third > tracked".into()));
    fixture.mgr.save_repo_config("repo", &repo).unwrap();
    let error = fixture.cleanup(approved).unwrap_err();
    let approved = error
        .downcast_ref::<UncommittedConfirmationRequired>()
        .unwrap()
        .changes
        .clone()
        .unwrap();
    assert_eq!(std::fs::read_to_string(&tracked).unwrap(), "third");
    fixture.cleanup(approved).unwrap();
    assert!(fixture.mgr.load_workspace("task").is_ok());
    assert_eq!(
        std::fs::read_to_string(Path::new(&fixture.source).join("tracked")).unwrap(),
        "initial"
    );
}

#[test]
fn cleanup_rejects_reused_identity_active_status_and_unregistered_paths() {
    let fixture = Fixture::new();
    let sink = CollectingSink::new();
    let ctx = RequestContext::new(&sink, EnvSnapshot::capture());
    let error = cleanup_archived_workspace(
        &fixture.mgr,
        &RealRunner,
        &ctx,
        &CleanupRequest {
            name: "task".into(),
            expected_created_at: Some("stale".into()),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("changed"));
    fixture
        .mgr
        .move_workspace(
            "task",
            &WorkspaceStatus::Canceled,
            &WorkspaceStatus::Pending,
        )
        .unwrap();
    assert!(fixture
        .cleanup(Vec::new())
        .unwrap_err()
        .to_string()
        .contains("only done or canceled"));
    fixture
        .mgr
        .move_workspace(
            "task",
            &WorkspaceStatus::Pending,
            &WorkspaceStatus::Canceled,
        )
        .unwrap();
    git(
        &fixture.source,
        &[
            "worktree",
            "remove",
            &format!("{}/repo", fixture.workspace.workspace_dir),
        ],
    );
    std::fs::create_dir(Path::new(&fixture.workspace.workspace_dir).join("repo")).unwrap();
    assert!(fixture
        .cleanup(Vec::new())
        .unwrap_err()
        .to_string()
        .contains("not a registered worktree"));
}

#[test]
fn repository_removal_protects_active_and_retained_archived_workspaces() {
    for status in [
        WorkspaceStatus::Pending,
        WorkspaceStatus::InProgress,
        WorkspaceStatus::Done,
        WorkspaceStatus::Canceled,
    ] {
        let fixture = Fixture::new();
        if status != WorkspaceStatus::Canceled {
            fixture
                .mgr
                .move_workspace("task", &WorkspaceStatus::Canceled, &status)
                .unwrap();
        }
        let sink = CollectingSink::new();
        let ctx = RequestContext::new(&sink, EnvSnapshot::capture());
        let request = RemoveRepoRequest {
            name: "repo".into(),
        };
        let error = remove_repo(&fixture.mgr, &ctx, &request).unwrap_err();
        assert!(error.to_string().contains("task"));
        assert!(fixture.mgr.load_repo_config("repo").is_ok());
        if matches!(status, WorkspaceStatus::Done | WorkspaceStatus::Canceled) {
            fixture.cleanup(Vec::new()).unwrap();
            remove_repo(&fixture.mgr, &ctx, &request).unwrap();
            assert!(fixture.mgr.load_repo_config("repo").is_err());
            assert!(fixture.mgr.load_workspace("task").is_ok());
            assert!(Path::new(&fixture.source).join("tracked").exists());
            git(&fixture.source, &["rev-parse", "zootree/task"]);
        }
    }
}

#[test]
fn cleanup_removes_missing_worktree_registration_and_protects_source_paths() {
    let fixture = Fixture::new();
    std::fs::remove_dir_all(&fixture.workspace.workspace_dir).unwrap();
    assert!(git(&fixture.source, &["worktree", "list", "--porcelain"])
        .contains(&fixture.workspace.workspace_dir));
    fixture.cleanup(Vec::new()).unwrap();
    assert!(!git(&fixture.source, &["worktree", "list", "--porcelain"])
        .contains(&fixture.workspace.workspace_dir));
    let mut malformed = fixture.workspace.clone();
    malformed.workspace_dir = fixture.source.clone();
    malformed.repos.clear();
    fixture
        .mgr
        .save_workspace(&WorkspaceStatus::Canceled, &malformed)
        .unwrap();
    assert!(fixture
        .cleanup(Vec::new())
        .unwrap_err()
        .to_string()
        .contains("source repository"));
    assert!(fixture
        .prune(&fixture.workspace.created_at)
        .unwrap_err()
        .to_string()
        .contains("source repository"));
    assert!(Path::new(&fixture.source).join("tracked").exists());
}

#[test]
fn repository_removal_waits_for_workspace_mutations_to_finish() {
    let fixture = Fixture::new();
    fixture.cleanup(Vec::new()).unwrap();
    let lock = fixture.mgr.lock_workspace("task").unwrap();
    let sink = CollectingSink::new();
    let ctx = RequestContext::new(&sink, EnvSnapshot::capture());
    let request = RemoveRepoRequest {
        name: "repo".into(),
    };
    let error = remove_repo(&fixture.mgr, &ctx, &request).unwrap_err();
    assert!(error
        .downcast_ref::<zootree::config::WorkspaceBusy>()
        .is_some());
    assert!(fixture.mgr.load_repo_config("repo").is_ok());
    drop(lock);
    remove_repo(&fixture.mgr, &ctx, &request).unwrap();
}

#[test]
fn repository_removal_observes_a_workspace_published_by_concurrent_creation() {
    let fixture = Fixture::new();
    let allocation = fixture.mgr.lock_workspace_allocation().unwrap();
    let base = fixture.mgr.base_dir.clone();
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let mgr = ConfigManager::with_base_dir(base);
        let sink = CollectingSink::new();
        let ctx = RequestContext::new(&sink, EnvSnapshot::capture());
        started_tx.send(()).unwrap();
        let result = remove_repo(
            &mgr,
            &ctx,
            &RemoveRepoRequest {
                name: "repo".into(),
            },
        );
        done_tx
            .send(result.map_err(|error| error.to_string()))
            .unwrap();
    });
    started_rx.recv().unwrap();
    assert!(done_rx
        .recv_timeout(std::time::Duration::from_millis(50))
        .is_err());
    fixture
        .mgr
        .move_workspace(
            "task",
            &WorkspaceStatus::Canceled,
            &WorkspaceStatus::Pending,
        )
        .unwrap();
    drop(allocation);
    let error = done_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap()
        .unwrap_err();
    assert!(error.contains("task"));
    assert!(fixture.mgr.load_repo_config("repo").is_ok());
    worker.join().unwrap();
}
