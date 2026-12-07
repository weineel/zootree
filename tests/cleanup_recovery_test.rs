#![cfg(unix)]

use std::fs;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

static REPO_TEST: Mutex<()> = Mutex::new(());
use zootree::config::repo::RepoConfig;
use zootree::config::workspace::{Event, RepoEntry, WorkspaceConfig, WorkspaceStatus};
use zootree::config::ConfigManager;
use zootree::runner::{CommandRunner, CommandSpec, RealRunner};
use zootree::service::cleanup_recovery::{CleanupProcesses, CleanupRecovery};
use zootree::service::context::CollectingSink;
use zootree::service::lifecycle::{cancel_workspace, done_workspace, CancelRequest, DoneRequest};
use zootree::service::{EnvSnapshot, RequestContext, ServiceEvent};

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}

struct InterruptRemoval {
    worktree: PathBuf,
    interrupt: AtomicBool,
    pushes: AtomicUsize,
    process: bool,
}

impl CommandRunner for InterruptRemoval {
    fn run(&self, spec: &CommandSpec) -> anyhow::Result<Output> {
        if spec.program == "lsof" {
            let listing = if self.process {
                format!("p42000\ncnode\nn{}\n", self.worktree.display())
            } else {
                String::new()
            };
            return Ok(Output {
                status: ExitStatus::from_raw(0),
                stdout: listing.into_bytes(),
                stderr: vec![],
            });
        }
        if spec.program == "git" && spec.args.get(2).is_some_and(|arg| arg == "push") {
            self.pushes.fetch_add(1, Ordering::SeqCst);
        }
        if spec.program == "git"
            && spec.args.iter().any(|a| a == "remove")
            && spec
                .args
                .last()
                .is_some_and(|a| Path::new(a) == self.worktree)
            && self.interrupt.swap(false, Ordering::SeqCst)
        {
            // Git sees the worktree as missing and removes its registration.
            // Preserve the original directory inode while injecting the residue.
            let held = self.worktree.with_extension("held");
            fs::rename(&self.worktree, &held)?;
            let result = RealRunner.run(spec);
            fs::rename(held, &self.worktree)?;
            assert!(result?.status.success());
            return Ok(Output {
                status: ExitStatus::from_raw(255 << 8),
                stdout: Vec::new(),
                stderr: b"error: failed to delete: Directory not empty\n".to_vec(),
            });
        }
        RealRunner.run(spec)
    }

    fn run_interactive(&self, spec: &CommandSpec) -> anyhow::Result<ExitStatus> {
        RealRunner.run_interactive(spec)
    }
}

struct Fixture {
    _temp: tempfile::TempDir,
    manager: ConfigManager,
    source: PathBuf,
    workspace: PathBuf,
    worktree: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let manager = ConfigManager::with_base_dir(temp.path().join("config"));
        manager.ensure_dirs().unwrap();
        let created_at = chrono::Local::now().to_rfc3339();
        let source = temp.path().join("source");
        let workspace = temp.path().join("workspaces/task");
        let worktree = workspace.join("app");
        fs::create_dir_all(&source).unwrap();
        git(&source, &["init", "-b", "main", "-q"]);
        git(&source, &["config", "user.name", "Fixture"]);
        git(
            &source,
            &["config", "user.email", "fixture@example.invalid"],
        );
        git(&source, &["config", "commit.gpgsign", "false"]);
        git(
            &source,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "--allow-empty",
                "-qm",
                "initial",
            ],
        );
        git(
            &source,
            &[
                "worktree",
                "add",
                "-qb",
                "zootree/task",
                worktree.to_str().unwrap(),
            ],
        );
        fs::write(worktree.join(".local"), "recover me").unwrap();
        manager
            .save_repo_config(
                "app",
                &RepoConfig {
                    path: source.to_str().unwrap().into(),
                    default_target_branch: None,
                    copy_files: Vec::new(),
                    hooks: Default::default(),
                    lazygit: None,
                },
            )
            .unwrap();
        let task = WorkspaceConfig {
            name: "task".into(),
            title: "Task".into(),
            description: String::new(),
            branch: "zootree/task".into(),
            workspace_dir: workspace.to_str().unwrap().into(),
            created_at,
            agent_cli: None,
            multiplexer: Default::default(),
            multiplexer_state: Default::default(),
            repos: vec![RepoEntry {
                name: "app".into(),
                target_branch: Some("main".into()),
            }],
            events: vec![Event {
                action: "started".into(),
                timestamp: chrono::Local::now().to_rfc3339(),
                detail: None,
            }],
        };
        manager
            .save_workspace(&WorkspaceStatus::InProgress, &task)
            .unwrap();
        Self {
            _temp: temp,
            manager,
            source,
            workspace,
            worktree,
        }
    }

    fn runner(&self) -> InterruptRemoval {
        InterruptRemoval {
            worktree: self.worktree.clone(),
            interrupt: AtomicBool::new(true),
            pushes: AtomicUsize::new(0),
            process: false,
        }
    }
}

#[test]
fn cancel_resumes_from_a_deregistered_worktree_and_reports_its_backup() {
    let _serial = REPO_TEST.lock().unwrap_or_else(|error| error.into_inner());
    let fixture = Fixture::new();
    let runner = fixture.runner();
    let sink = CollectingSink::new();
    let ctx = RequestContext::new(&sink, EnvSnapshot::capture());
    let request = CancelRequest {
        name: "task".into(),
        confirmed_uncommitted: true,
        ..Default::default()
    };
    let error = cancel_workspace(&fixture.manager, &runner, &ctx, &request).unwrap_err();
    assert!(
        format!("{error:#}").contains("continue cleanup"),
        "{error:#}"
    );
    assert_eq!(
        fixture.manager.load_workspace("task").unwrap().0,
        WorkspaceStatus::InProgress
    );
    assert!(!git(&fixture.source, &["worktree", "list"]).contains("/task/app"));

    let retry = CancelRequest {
        cleanup_recovery: Some(Default::default()),
        ..request
    };
    cancel_workspace(&fixture.manager, &runner, &ctx, &retry).unwrap();
    assert!(!fixture.workspace.exists());
    assert_eq!(
        fixture.manager.load_workspace("task").unwrap().0,
        WorkspaceStatus::Canceled
    );
    let backup = sink
        .events()
        .into_iter()
        .find_map(|event| match event {
            ServiceEvent::Step(line) => line.strip_prefix("Backup: ").map(PathBuf::from),
            _ => None,
        })
        .expect("backup is shown in the operation output");
    assert_eq!(
        fs::read_to_string(backup.join(".local")).unwrap(),
        "recover me"
    );
}

#[test]
fn completing_after_a_failed_cleanup_preserves_the_completed_merge_and_push() {
    let _serial = REPO_TEST.lock().unwrap_or_else(|error| error.into_inner());
    let fixture = Fixture::new();
    let runner = fixture.runner();
    let remote = fixture.source.with_extension("git");
    git(
        &fixture.source,
        &["clone", "--bare", ".", remote.to_str().unwrap()],
    );
    git(
        &fixture.source,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    fs::rename(
        fixture.worktree.join(".local"),
        fixture.worktree.join("committed"),
    )
    .unwrap();
    git(&fixture.worktree, &["add", "committed"]);
    git(&fixture.worktree, &["commit", "-m", "Changes"]);
    let sink = CollectingSink::new();
    let ctx = RequestContext::new(&sink, EnvSnapshot::capture());
    let request = DoneRequest {
        name: "task".into(),
        push: true,
        ..Default::default()
    };
    let error = done_workspace(&fixture.manager, &runner, &ctx, &request).unwrap_err();
    assert!(
        format!("{error:#}").contains("continue cleanup"),
        "{error:#}"
    );
    let merged = git(&fixture.source, &["rev-parse", "main"]);
    assert_eq!(git(&remote, &["rev-parse", "main"]), merged);
    assert_eq!(runner.pushes.load(Ordering::SeqCst), 1);
    assert_eq!(
        fixture.manager.load_workspace("task").unwrap().0,
        WorkspaceStatus::InProgress
    );

    let retry = DoneRequest {
        cleanup_recovery: Some(Default::default()),
        ..request
    };
    done_workspace(&fixture.manager, &runner, &ctx, &retry).unwrap();
    assert_eq!(
        fixture.manager.load_workspace("task").unwrap().0,
        WorkspaceStatus::Done
    );
    assert_eq!(git(&fixture.source, &["rev-parse", "main"]), merged);
    assert_eq!(runner.pushes.load(Ordering::SeqCst), 1);
    assert!(!fixture.workspace.exists());
}

#[test]
fn cancellation_can_use_exact_legacy_failure_evidence() {
    let _serial = REPO_TEST.lock().unwrap_or_else(|error| error.into_inner());
    let fixture = Fixture::new();
    let runner = fixture.runner();
    runner
        .run(&CommandSpec {
            program: "git".into(),
            cwd: None,
            env: Default::default(),
            env_remove: vec![],
            args: vec![
                "-C".into(),
                fixture.source.to_str().unwrap().into(),
                "worktree".into(),
                "remove".into(),
                "--force".into(),
                fixture.worktree.to_str().unwrap().into(),
            ],
        })
        .unwrap();
    let sink = CollectingSink::new();
    let ctx = RequestContext::new(&sink, EnvSnapshot::capture());
    let token = fixture.manager.load_workspace("task").unwrap().1.created_at;
    let mut request = CancelRequest {
        name: "task".into(),
        cleanup_recovery: Some(CleanupRecovery {
            expected_created_at: Some(token),
            expected_plan_id: None,
            legacy_gitdir: Some(
                fs::read_to_string(fixture.worktree.join(".git"))
                    .unwrap()
                    .trim()
                    .strip_prefix("gitdir: ")
                    .unwrap()
                    .into(),
            ),
            legacy_path: Some(
                fixture
                    .workspace
                    .join("other")
                    .to_string_lossy()
                    .into_owned(),
            ),
        }),
        ..Default::default()
    };
    assert!(cancel_workspace(&fixture.manager, &runner, &ctx, &request).is_err());
    assert!(fixture.worktree.join(".local").is_file());
    request.cleanup_recovery.as_mut().unwrap().legacy_path =
        Some(fixture.worktree.to_string_lossy().into_owned());
    let mut wrong = request.clone();
    let witness = wrong.cleanup_recovery.as_mut().unwrap();
    witness.legacy_gitdir = Some(
        fixture
            .source
            .join(".git/worktrees/other")
            .to_string_lossy()
            .into_owned(),
    );
    assert!(cancel_workspace(&fixture.manager, &runner, &ctx, &wrong).is_err());
    assert!(fixture.worktree.join(".local").is_file());
    cancel_workspace(&fixture.manager, &runner, &ctx, &request).unwrap();
    assert!(!fixture.workspace.exists());
    assert_eq!(
        fixture.manager.load_workspace("task").unwrap().0,
        WorkspaceStatus::Canceled
    );
}

#[test]
fn cancellation_leaves_a_replacement_directory_alone() {
    let _serial = REPO_TEST.lock().unwrap_or_else(|error| error.into_inner());
    let fixture = Fixture::new();
    let runner = fixture.runner();
    let sink = CollectingSink::new();
    let ctx = RequestContext::new(&sink, EnvSnapshot::capture());
    let mut request = CancelRequest {
        name: "task".into(),
        confirmed_uncommitted: true,
        ..Default::default()
    };
    assert!(cancel_workspace(&fixture.manager, &runner, &ctx, &request).is_err());
    let original = fixture.source.parent().unwrap().join("original");
    fs::rename(&fixture.worktree, &original).unwrap();
    fs::create_dir(&fixture.worktree).unwrap();
    fs::copy(original.join(".git"), fixture.worktree.join(".git")).unwrap();
    fs::write(fixture.worktree.join("other"), "untouched").unwrap();
    request.cleanup_recovery = Some(Default::default());
    let error = cancel_workspace(&fixture.manager, &runner, &ctx, &request).unwrap_err();
    assert!(format!("{error:#}").contains("directory"), "{error:#}");
    assert_eq!(
        fs::read_to_string(fixture.worktree.join("other")).unwrap(),
        "untouched"
    );
    assert_eq!(
        fixture.manager.load_workspace("task").unwrap().0,
        WorkspaceStatus::InProgress
    );
}

#[test]
fn the_preflight_reports_known_processes_before_removing_any_worktree() {
    let _serial = REPO_TEST.lock().unwrap_or_else(|error| error.into_inner());
    let fixture = Fixture::new();
    let mut runner = fixture.runner();
    runner.process = true;
    runner.interrupt.store(false, Ordering::SeqCst);
    let sink = CollectingSink::new();
    let ctx = RequestContext::new(&sink, EnvSnapshot::capture());
    let mut request = CancelRequest {
        name: "task".into(),
        confirmed_uncommitted: true,
        confirmed_processes: Some(vec![]),
        ..Default::default()
    };
    let error = cancel_workspace(&fixture.manager, &runner, &ctx, &request).unwrap_err();
    let known = &error.downcast_ref::<CleanupProcesses>().unwrap().0;
    assert_eq!(known[0].command, "node");
    assert!(fixture.worktree.join(".git").is_file());
    request.confirmed_processes = Some(known.clone());
    cancel_workspace(&fixture.manager, &runner, &ctx, &request).unwrap();
    assert!(!fixture.workspace.exists());
}

#[test]
fn a_fresh_preflight_can_integrate_new_commits_after_another_worktree_was_deregistered() {
    let _serial = REPO_TEST.lock().unwrap_or_else(|error| error.into_inner());
    let fixture = Fixture::new();
    fs::remove_file(fixture.worktree.join(".local")).unwrap();
    let other_source = fixture.source.with_file_name("other-source");
    let other_worktree = fixture.workspace.join("other");
    git(
        &fixture.source,
        &["clone", "-q", ".", other_source.to_str().unwrap()],
    );
    git(&other_source, &["config", "user.name", "Fixture"]);
    git(
        &other_source,
        &["config", "user.email", "fixture@example.invalid"],
    );
    git(&other_source, &["config", "commit.gpgsign", "false"]);
    git(
        &other_source,
        &[
            "worktree",
            "add",
            "-qb",
            "zootree/task",
            other_worktree.to_str().unwrap(),
        ],
    );
    let mut other = fixture.manager.load_repo_config("app").unwrap();
    other.path = other_source.to_string_lossy().into_owned();
    fixture.manager.save_repo_config("other", &other).unwrap();
    let (status, mut task) = fixture.manager.load_workspace("task").unwrap();
    task.repos.push(RepoEntry {
        name: "other".into(),
        target_branch: Some("main".into()),
    });
    fixture.manager.save_workspace(&status, &task).unwrap();

    let runner = fixture.runner();
    let sink = CollectingSink::new();
    let ctx = RequestContext::new(&sink, EnvSnapshot::capture());
    let request = DoneRequest {
        name: "task".into(),
        ..Default::default()
    };
    let error = done_workspace(&fixture.manager, &runner, &ctx, &request).unwrap_err();
    assert!(
        format!("{error:#}").contains("continue cleanup"),
        "{error:#}"
    );
    let original = git(&fixture.source, &["rev-parse", "main"]);
    assert!(!git(&fixture.source, &["worktree", "list"]).contains("/task/app"));

    fs::write(other_worktree.join("new"), "new work").unwrap();
    git(&other_worktree, &["add", "new"]);
    git(&other_worktree, &["commit", "-m", "Since preflight"]);
    let retry = DoneRequest {
        cleanup_recovery: Some(Default::default()),
        ..request.clone()
    };
    let error = done_workspace(&fixture.manager, &runner, &ctx, &retry).unwrap_err();
    assert!(
        format!("{error:#}").contains("fresh preflight"),
        "{error:#}"
    );
    assert!(other_worktree.join("new").is_file());

    done_workspace(&fixture.manager, &runner, &ctx, &request).unwrap();
    assert_eq!(git(&other_source, &["show", "main:new"]), "new work");
    assert_eq!(git(&fixture.source, &["rev-parse", "main"]), original);
    assert_eq!(
        fixture.manager.load_workspace("task").unwrap().0,
        WorkspaceStatus::Done
    );
}
