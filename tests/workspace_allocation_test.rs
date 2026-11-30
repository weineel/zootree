//! Real, temporary Git repositories: ownership and retry contracts must hold
//! beyond the command-recording doubles in service tests.
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Barrier};
use zootree::cli::create_flow::{CreateDraft, RepoDraftEntry};
use zootree::config::global::{GlobalConfig, HookValue};
use zootree::config::repo::RepoConfig;
use zootree::config::template::TemplateConfig;
use zootree::config::workspace::WorkspaceStatus;
use zootree::config::ConfigManager;
use zootree::core::git::GitOps;
use zootree::runner::{CommandRunner, CommandSpec, RealRunner};
use zootree::service::context::CollectingSink;
use zootree::service::create::{
    allocate_draft_name, create_prepared_workspace, create_workspace, create_workspace_from_draft,
    prepare_create, CreateRequest,
};
use zootree::service::start::{start_workspace, StartRequest};
use zootree::service::{EnvSnapshot, RequestContext};

struct Fixture {
    tmp: tempfile::TempDir,
    mgr: ConfigManager,
    global: GlobalConfig,
}

fn git(path: &Path, args: &[&str]) -> String {
    let output = RealRunner
        .run(&CommandSpec {
            program: "git".into(),
            args: args.iter().map(|s| s.to_string()).collect(),
            cwd: Some(path.to_string_lossy().into_owned()),
            env: HashMap::from([
                ("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()),
                ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
                ("GIT_AUTHOR_NAME".into(), "Fixture".into()),
                ("GIT_AUTHOR_EMAIL".into(), "fixture@example.invalid".into()),
                ("GIT_COMMITTER_NAME".into(), "Fixture".into()),
                (
                    "GIT_COMMITTER_EMAIL".into(),
                    "fixture@example.invalid".into(),
                ),
            ]),
            env_remove: vec![
                "GIT_DIR".into(),
                "GIT_WORK_TREE".into(),
                "GIT_INDEX_FILE".into(),
            ],
        })
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

impl Fixture {
    fn new(repos: &[&str]) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let mgr = ConfigManager::with_base_dir(tmp.path().join(".config/zootree"));
        mgr.ensure_dirs().unwrap();
        let global = GlobalConfig {
            workspace_root: tmp.path().join("workspaces").to_string_lossy().into_owned(),
            ..Default::default()
        };
        mgr.save_global_config(&global).unwrap();
        for name in repos {
            let path = tmp.path().join(name);
            std::fs::create_dir(&path).unwrap();
            git(&path, &["-c", "init.templateDir=", "init", "-b", "main"]);
            git(
                &path,
                &[
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "--allow-empty",
                    "-m",
                    "Base",
                ],
            );
            mgr.save_repo_config(
                name,
                &RepoConfig {
                    path: path.to_string_lossy().into_owned(),
                    default_target_branch: Some("main".into()),
                    copy_files: vec![],
                    hooks: Default::default(),
                    lazygit: None,
                },
            )
            .unwrap();
        }
        Self { tmp, mgr, global }
    }

    fn request(&self, name: Option<&str>, branch: Option<&str>, repos: &[&str]) -> CreateRequest {
        CreateRequest {
            title: Some("Allocation fixture".into()),
            name: name.map(str::to_string),
            branch: branch.map(str::to_string),
            repos: Some(
                repos
                    .iter()
                    .map(|r| (r.to_string(), Some("main".into())))
                    .collect(),
            ),
            ..Default::default()
        }
    }

    fn create(
        &self,
        req: &CreateRequest,
    ) -> anyhow::Result<zootree::service::create::CreateOutcome> {
        let sink = CollectingSink::new();
        create_workspace(
            &self.mgr,
            &RealRunner,
            &RequestContext::new(&sink, EnvSnapshot::default()),
            req,
        )
    }

    fn start(&self, name: &str) -> anyhow::Result<zootree::service::start::SessionOutcome> {
        let sink = CollectingSink::new();
        start_workspace(
            &self.mgr,
            &RealRunner,
            &RequestContext::new(&sink, EnvSnapshot::default()),
            &StartRequest {
                name: name.into(),
                no_multiplexer: true,
                ..Default::default()
            },
        )
    }
}

#[test]
fn automatic_candidates_skip_history_in_any_repo_and_preserve_old_sha() {
    let f = Fixture::new(&["api", "web"]);
    let web = f.tmp.path().join("web");
    git(&web, &["branch", "zootree/tall-wren"]);
    git(&web, &["branch", "zootree/tall-wren-7"]);
    let old_sha = git(&web, &["rev-parse", "zootree/tall-wren"]);
    let mut draft = CreateDraft::new("Fixture", "candidate", &f.global);
    draft.repos = vec![
        RepoDraftEntry::new("api", "main", true),
        RepoDraftEntry::new("web", "main", true),
    ];
    allocate_draft_name(
        &f.mgr,
        &RealRunner,
        &f.global,
        &mut draft,
        ["tall-wren", "tall-wren-7", "calm-fox"].map(str::to_string),
    )
    .unwrap();
    assert_eq!(draft.name, "calm-fox");
    let sink = CollectingSink::new();
    create_workspace_from_draft(
        &f.mgr,
        &RealRunner,
        &RequestContext::new(&sink, EnvSnapshot::default()),
        draft,
    )
    .unwrap();
    f.start("calm-fox").unwrap();
    assert_eq!(git(&web, &["rev-parse", "zootree/tall-wren"]), old_sha);
    for name in ["api", "web"] {
        let worktree = Path::new(&f.global.workspace_root)
            .join("calm-fox")
            .join(name);
        assert_eq!(
            git(&worktree, &["branch", "--show-current"]),
            "zootree/calm-fox"
        );
        assert_eq!(
            git(&worktree, &["rev-parse", "HEAD"]),
            git(&f.tmp.path().join(name), &["rev-parse", "main"])
        );
    }
}

#[test]
fn explicit_inputs_and_templates_validate_the_actual_branch() {
    let f = Fixture::new(&["api", "web"]);
    git(&f.tmp.path().join("web"), &["branch", "custom/history"]);
    git(&f.tmp.path().join("web"), &["branch", "zootree/explicit"]);
    f.mgr
        .save_template(
            "both",
            &TemplateConfig {
                repos: vec!["api".into(), "web".into()],
                multiplexer: Default::default(),
            },
        )
        .unwrap();
    for name in [None, Some("explicit")] {
        let mut req = f.request(name, Some("custom/history"), &["api", "web"]);
        req.repos = None;
        req.template = Some("both".into());
        let err = f.create(&req).unwrap_err();
        let message = format!("{err:#}");
        assert!(
            message.contains("custom/history")
                && message.contains("web")
                && message.contains("not used by a worktree"),
            "{message}"
        );
    }
    // A prefix match is not an exact local branch collision.
    let outcome = f
        .create(&f.request(Some("explicit"), Some("custom/hist"), &["api", "web"]))
        .unwrap();
    assert_eq!(outcome.workspace.name, "explicit");
    assert_eq!(outcome.workspace.branch, "custom/hist");
    assert_eq!(
        f.mgr
            .list_workspaces(None::<&[WorkspaceStatus]>)
            .unwrap()
            .len(),
        1
    );
    assert!(!Path::new(&f.global.workspace_root).exists());
}

#[test]
fn directory_and_pending_branch_reservations_are_independent_occupancy() {
    let f = Fixture::new(&["api", "web"]);
    std::fs::create_dir_all(Path::new(&f.global.workspace_root).join("orphan")).unwrap();
    let first = f
        .create(&f.request(Some("first"), Some("reserved"), &["api"]))
        .unwrap();
    let conflict = f
        .create(&f.request(Some("second"), Some("reserved"), &["api"]))
        .unwrap_err();
    assert!(conflict
        .to_string()
        .contains("reserved by workspace 'first'"));
    let alias = f.mgr.load_repo_config("api").unwrap();
    f.mgr.save_repo_config("api-alias", &alias).unwrap();
    assert!(f
        .create(&f.request(Some("alias"), Some("reserved"), &["api-alias"]))
        .unwrap_err()
        .to_string()
        .contains("reserved by workspace 'first'"));
    // The same branch in a disjoint repo is available.
    f.create(&f.request(Some("third"), Some("reserved"), &["web"]))
        .unwrap();
    assert!(f
        .create(&f.request(Some("orphan"), None, &["api"]))
        .unwrap_err()
        .to_string()
        .contains("directory"));
    let mut draft = CreateDraft::new("Fixture", "candidate", &f.global);
    draft.repos = vec![RepoDraftEntry::new("api", "main", true)];
    // Reserve the default branch of a different candidate.
    let mut saved = first.workspace;
    saved.branch = "zootree/pending".into();
    f.mgr
        .save_workspace(&WorkspaceStatus::Pending, &saved)
        .unwrap();
    allocate_draft_name(
        &f.mgr,
        &RealRunner,
        &f.global,
        &mut draft,
        ["first", "orphan", "pending", "free"].map(str::to_string),
    )
    .unwrap();
    assert_eq!(draft.name, "free");
}

#[test]
fn start_preflights_all_repos_before_mutation_and_reports_worktree_usage() {
    let f = Fixture::new(&["api", "web"]);
    let outcome = f
        .create(&f.request(Some("late"), None, &["api", "web"]))
        .unwrap();
    let web = f.tmp.path().join("web");
    let external = f.tmp.path().join("external");
    git(
        &web,
        &[
            "worktree",
            "add",
            "-b",
            "zootree/late",
            external.to_str().unwrap(),
            "main",
        ],
    );
    let old_sha = git(&web, &["rev-parse", "zootree/late"]);
    let before = f.mgr.load_workspace("late").unwrap();
    let err = f.start("late").unwrap_err();
    let message = format!("{err:#}");
    assert!(
        message.contains("web")
            && message.contains("zootree/late")
            && message.contains("used by worktree")
            && message.contains("zootree edit late"),
        "{message}"
    );
    assert!(!Path::new(&outcome.workspace.workspace_dir).exists());
    assert!(!GitOps::new(&RealRunner)
        .branch_exists(f.tmp.path().join("api").to_str().unwrap(), "zootree/late")
        .unwrap());
    assert_eq!(git(&web, &["rev-parse", "zootree/late"]), old_sha);
    assert_eq!(f.mgr.load_workspace("late").unwrap(), before);
}

#[test]
fn hook_failure_removes_only_created_resources_and_retry_succeeds() {
    let f = Fixture::new(&["api", "web"]);
    let web = f.tmp.path().join("web");
    git(&web, &["branch", "history"]);
    let old_sha = git(&web, &["rev-parse", "history"]);
    let mut config = f.mgr.load_repo_config("web").unwrap();
    config.hooks.post_create = Some(HookValue::Simple("exit 42".into()));
    f.mgr.save_repo_config("web", &config).unwrap();
    let outcome = f
        .create(&f.request(Some("retry"), None, &["api", "web"]))
        .unwrap();
    let before = f.mgr.load_workspace("retry").unwrap();
    assert!(f
        .start("retry")
        .unwrap_err()
        .to_string()
        .contains("hook failed"));
    assert_eq!(f.mgr.load_workspace("retry").unwrap(), before);
    assert!(!Path::new(&outcome.workspace.workspace_dir).exists());
    for name in ["api", "web"] {
        assert!(!GitOps::new(&RealRunner)
            .branch_exists(f.tmp.path().join(name).to_str().unwrap(), "zootree/retry")
            .unwrap());
        assert_eq!(
            GitOps::new(&RealRunner)
                .worktrees(f.tmp.path().join(name).to_str().unwrap())
                .unwrap()
                .len(),
            1
        );
    }
    assert_eq!(git(&web, &["rev-parse", "history"]), old_sha);
    config.hooks.post_create = None;
    f.mgr.save_repo_config("web", &config).unwrap();
    f.start("retry").unwrap();
    assert_eq!(
        f.mgr.load_workspace("retry").unwrap().0,
        WorkspaceStatus::InProgress
    );
}

#[test]
fn prepared_daemon_allocation_rechecks_external_git_before_persisting() {
    let f = Fixture::new(&["api"]);
    let prepared = prepare_create(&f.mgr, &RealRunner, &f.request(None, None, &["api"])).unwrap();
    let name = prepared.name().to_string();
    let branch = format!("zootree/{name}");
    git(&f.tmp.path().join("api"), &["branch", &branch]);
    let sink = CollectingSink::new();
    let error = create_prepared_workspace(
        &f.mgr,
        &RealRunner,
        &RequestContext::new(&sink, EnvSnapshot::default()),
        prepared,
    )
    .unwrap_err();
    assert!(error.to_string().contains(&branch));
    assert!(f
        .mgr
        .list_workspaces(None::<&[WorkspaceStatus]>)
        .unwrap()
        .is_empty());
    // A rejected reservation releases its lock.
    f.create(&f.request(Some("next"), None, &["api"])).unwrap();
}

#[test]
fn concurrent_creates_cannot_reserve_the_same_repo_branch_or_overwrite_names() {
    let f = Fixture::new(&["api"]);
    for same_name in [false, true] {
        let barrier = Arc::new(Barrier::new(4));
        let results = std::thread::scope(|scope| {
            let workers = (0..4)
                .map(|i| {
                    let barrier = barrier.clone();
                    let base = f.mgr.base_dir.clone();
                    let name = if same_name {
                        "same".to_string()
                    } else {
                        format!("worker-{i}")
                    };
                    let request = f.request(
                        Some(&name),
                        Some(if same_name { "second" } else { "shared" }),
                        &["api"],
                    );
                    scope.spawn(move || {
                        let mgr = ConfigManager::with_base_dir(base);
                        let sink = CollectingSink::new();
                        barrier.wait();
                        create_workspace(
                            &mgr,
                            &RealRunner,
                            &RequestContext::new(&sink, EnvSnapshot::default()),
                            &request,
                        )
                        .is_ok()
                    })
                })
                .collect::<Vec<_>>();
            workers
                .into_iter()
                .map(|w| w.join().unwrap())
                .collect::<Vec<_>>()
        });
        assert_eq!(results.iter().filter(|ok| **ok).count(), 1, "{results:?}");
    }
    assert_eq!(
        f.mgr
            .list_workspaces(None::<&[WorkspaceStatus]>)
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn second_repo_race_preserves_external_branch_and_rolls_back_first_repo() {
    let f = Fixture::new(&["api", "web"]);
    f.create(&f.request(Some("raced"), None, &["api", "web"]))
        .unwrap();
    struct RaceOnAdd {
        web: String,
    }
    impl CommandRunner for RaceOnAdd {
        fn run(&self, spec: &CommandSpec) -> anyhow::Result<std::process::Output> {
            if spec.args.get(1) == Some(&self.web)
                && spec.args.windows(2).any(|w| w == ["worktree", "add"])
            {
                // An external process wins the branch between preflight and add.
                git(Path::new(&self.web), &["branch", "zootree/raced"]);
            }
            RealRunner.run(spec)
        }

        fn run_interactive(&self, _spec: &CommandSpec) -> anyhow::Result<std::process::ExitStatus> {
            anyhow::bail!("fixture must not launch an interactive process")
        }
    }
    let sink = CollectingSink::new();
    let err = start_workspace(
        &f.mgr,
        &RaceOnAdd {
            web: f.tmp.path().join("web").to_string_lossy().into_owned(),
        },
        &RequestContext::new(&sink, EnvSnapshot::default()),
        &StartRequest {
            name: "raced".into(),
            no_multiplexer: true,
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(format!("{err:#}").contains("already exists"));
    assert!(!GitOps::new(&RealRunner)
        .branch_exists(f.tmp.path().join("api").to_str().unwrap(), "zootree/raced")
        .unwrap());
    assert_eq!(
        git(&f.tmp.path().join("web"), &["rev-parse", "zootree/raced"]),
        git(&f.tmp.path().join("web"), &["rev-parse", "main"])
    );
    assert_eq!(
        f.mgr.load_workspace("raced").unwrap().0,
        WorkspaceStatus::Pending
    );
    assert!(!Path::new(&f.global.workspace_root).join("raced").exists());
}

#[test]
fn actual_cli_rejects_the_historical_branch_fixture_before_saving_pending() {
    let f = Fixture::new(&["api"]);
    let repo = f.tmp.path().join("api");
    git(&repo, &["branch", "zootree/tall-wren"]);
    let old_sha = git(&repo, &["rev-parse", "zootree/tall-wren"]);
    let output = RealRunner
        .run(&CommandSpec {
            program: env!("CARGO_BIN_EXE_zootree").into(),
            args: [
                "create",
                "--title",
                "Fixture",
                "--description",
                "branch collision fixture",
                "--name",
                "tall-wren",
                "--branch",
                "zootree/tall-wren",
                "--repos",
                "api:main",
            ]
            .map(str::to_string)
            .to_vec(),
            cwd: Some(f.tmp.path().to_string_lossy().into_owned()),
            env: HashMap::from([
                ("HOME".into(), f.tmp.path().to_string_lossy().into_owned()),
                (
                    "XDG_CONFIG_HOME".into(),
                    f.tmp.path().join(".config").to_string_lossy().into_owned(),
                ),
            ]),
            env_remove: vec![],
        })
        .unwrap();
    assert!(!output.status.success());
    let message = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        message.contains("api")
            && message.contains("zootree/tall-wren")
            && message.contains("already exists"),
        "{message}"
    );
    assert!(f
        .mgr
        .list_workspaces(None::<&[WorkspaceStatus]>)
        .unwrap()
        .is_empty());
    assert_eq!(git(&repo, &["rev-parse", "zootree/tall-wren"]), old_sha);
}
