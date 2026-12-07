//! Workspace queries exercised through the public HTTP and command-line interfaces.
use serde_json::{json, Value};
use std::process::{Command, Output};
use std::time::Duration;
use tempfile::TempDir;
use zootree::config::workspace::{RepoEntry, WorkspaceConfig, WorkspaceStatus};
use zootree::config::ConfigManager;
use zootree::daemon::client::{request, HttpResponse};
use zootree::daemon::{self, DaemonHandle, DaemonOptions};

struct Fixture {
    home: TempDir,
    mgr: ConfigManager,
}

impl Fixture {
    fn new() -> Self {
        let home = tempfile::Builder::new().prefix("q").tempdir().unwrap();
        let mgr = ConfigManager::with_base_dir(home.path().join(".config/zootree"));
        mgr.ensure_dirs().unwrap();
        Self { home, mgr }
    }

    fn add(&self, name: &str, status: WorkspaceStatus, created_at: &str, repos: &[&str]) {
        self.mgr
            .save_workspace(
                &status,
                &WorkspaceConfig {
                    title: format!("Title of {name}"),
                    name: name.into(),
                    description: String::new(),
                    branch: format!("zootree/{name}"),
                    workspace_dir: self.home.path().join(name).to_string_lossy().into_owned(),
                    created_at: created_at.into(),
                    agent_cli: None,
                    multiplexer: Default::default(),
                    multiplexer_state: Default::default(),
                    repos: repos
                        .iter()
                        .map(|name| RepoEntry {
                            name: (*name).into(),
                            target_branch: None,
                        })
                        .collect(),
                    events: Vec::new(),
                },
            )
            .unwrap();
    }

    fn daemon(&self) -> RunningDaemon {
        RunningDaemon(Some(
            daemon::start(DaemonOptions::new(self.mgr.base_dir.clone())).unwrap(),
        ))
    }

    fn text(&self, name: &str, title: &str, description: &str) {
        let (status, mut config) = self.mgr.load_workspace(name).unwrap();
        config.title = title.into();
        config.description = description.into();
        self.mgr.save_workspace(&status, &config).unwrap();
    }

    fn cli(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_zootree"))
            .env("HOME", self.home.path())
            .args(args)
            .output()
            .unwrap()
    }
}

struct RunningDaemon(Option<DaemonHandle>);

impl RunningDaemon {
    fn get(&self, path: &str) -> HttpResponse {
        let daemon = self.0.as_ref().unwrap();
        request(
            &daemon.socket,
            "GET",
            path,
            Some(&daemon.token),
            Duration::from_secs(5),
        )
        .unwrap()
    }
}

impl Drop for RunningDaemon {
    fn drop(&mut self) {
        let daemon = self.0.take().unwrap();
        daemon.shutdown();
        daemon.join().unwrap();
    }
}

fn names(items: &Value) -> Vec<&str> {
    items
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["name"].as_str().unwrap())
        .collect()
}

#[test]
fn query_pages_use_absolute_creation_time_and_leave_legacy_lists_unchanged() {
    let f = Fixture::new();
    f.add(
        "zulu",
        WorkspaceStatus::Pending,
        "2026-12-05T09:00:00+08:00",
        &[],
    );
    f.add(
        "alpha",
        WorkspaceStatus::InProgress,
        "2026-12-05T02:00:00Z",
        &[],
    );
    f.add(
        "archived",
        WorkspaceStatus::Done,
        "2026-12-05T03:00:00Z",
        &[],
    );
    let daemon = f.daemon();

    let response = daemon.get("/workspace-query?limit=1");
    assert_eq!(response.status, 200, "{}", response.body);
    let page = response.json().unwrap();
    assert_eq!(names(&page["items"]), ["alpha"]);
    assert_eq!(page["total"], 2);
    assert_eq!(page["has_more"], true);
    assert!(page["next_cursor"].is_string());
    assert!(page["items"][0].get("description").is_none());
    assert_eq!(
        names(&daemon.get("/workspaces").json().unwrap()),
        ["zulu", "alpha"]
    );
    assert!(daemon.get("/status").json().unwrap()["capabilities"]
        .as_array()
        .unwrap()
        .contains(&json!("workspace_query")));
}

#[test]
fn cli_filters_return_complete_arrays_until_pagination_is_explicit() {
    let f = Fixture::new();
    for i in 0..35 {
        f.add(
            &format!("api-{i:02}"),
            WorkspaceStatus::Pending,
            "2026-12-05T00:00:00Z",
            &["api"],
        );
    }
    f.add(
        "other",
        WorkspaceStatus::Pending,
        "2026-12-05T01:00:00Z",
        &["web"],
    );
    let output = f.cli(&["list", "--repo", "api", "--query", "  TITLE  ", "--json"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let all: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(all.as_array().unwrap().len(), 35);
    assert_eq!(all[0]["name"], "api-00");

    let output = f.cli(&["list", "--repo", "api", "--limit", "31", "--json"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let page: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(page["items"].as_array().unwrap().len(), 31);
    assert_eq!(page["total"], 35);
    assert_eq!(page["has_more"], true);
}

#[test]
fn query_combines_repository_union_unassigned_and_trimmed_text_across_all_fields() {
    let f = Fixture::new();
    for (name, status, repos, time) in [
        (
            "by-title",
            WorkspaceStatus::Pending,
            vec!["api"],
            "12:00:00",
        ),
        (
            "by-desc",
            WorkspaceStatus::InProgress,
            vec!["web"],
            "11:00:00",
        ),
        ("mixed-name", WorkspaceStatus::Done, vec!["api"], "10:00:00"),
        ("plain", WorkspaceStatus::Canceled, vec![], "09:00:00"),
        (
            "wrong-repo",
            WorkspaceStatus::Pending,
            vec!["db"],
            "13:00:00",
        ),
        (
            "wrong-text",
            WorkspaceStatus::Pending,
            vec!["api"],
            "14:00:00",
        ),
    ] {
        f.add(name, status, &format!("2026-12-05T{time}Z"), &repos);
        f.text(name, "unrelated", "unrelated");
    }
    f.text("by-title", "MiXeD words", "unrelated");
    f.text("by-desc", "unrelated", "some MIXED words");
    f.text("plain", "unrelated", "mixed");
    f.text("wrong-repo", "mixed", "unrelated");
    let daemon = f.daemon();
    let response = daemon.get("/workspace-query?status=pending,in_progress&status=done,canceled&repo=api&repo=web&unassigned=true&keyword=%20MiXeD%20&limit=2");
    assert_eq!(response.status, 200, "{}", response.body);
    let page = response.json().unwrap();
    assert_eq!(names(&page["items"]), ["by-title", "by-desc"]);
    assert_eq!(page["total"], 4);
    let cursor = page["next_cursor"].as_str().unwrap();
    let next = daemon.get(&format!("/workspace-query?status=canceled,done,in_progress,pending&repo=web,api,api&unassigned=true&keyword=mixed&limit=40&cursor={cursor}"));
    assert_eq!(next.status, 200, "{}", next.body);
    let page = next.json().unwrap();
    assert_eq!(names(&page["items"]), ["mixed-name", "plain"]);
    assert_eq!(page["total"], 4);
    assert_eq!(page["has_more"], false);
    assert_eq!(page["next_cursor"], Value::Null);

    let page = daemon
        .get("/workspace-query?status=canceled&unassigned=true")
        .json()
        .unwrap();
    assert_eq!(names(&page["items"]), ["plain"]);
    let page = daemon
        .get("/workspace-query?status=pending,done&repo=api&keyword=mixed")
        .json()
        .unwrap();
    assert_eq!(names(&page["items"]), ["by-title", "mixed-name"]);
}

#[test]
fn query_cursor_preserves_order_after_head_insertions_and_boundary_removal() {
    let f = Fixture::new();
    for name in ["alpha", "beta"] {
        f.add(name, WorkspaceStatus::Pending, "2026-12-05T00:00:00Z", &[]);
    }
    f.add(
        "gamma",
        WorkspaceStatus::Pending,
        "2026-12-04T00:00:00Z",
        &[],
    );
    f.add("bad-z", WorkspaceStatus::Pending, "invalid", &[]);
    f.add("bad-a", WorkspaceStatus::Pending, "", &[]);
    let daemon = f.daemon();
    let page = daemon.get("/workspace-query?limit=1").json().unwrap();
    assert_eq!(names(&page["items"]), ["alpha"]);
    let cursor = page["next_cursor"].as_str().unwrap();
    f.add(
        "new-head",
        WorkspaceStatus::Pending,
        "2026-12-06T00:00:00Z",
        &[],
    );
    f.mgr
        .delete_workspace_config("alpha", &WorkspaceStatus::Pending)
        .unwrap();
    let page = daemon
        .get(&format!("/workspace-query?limit=99&cursor={cursor}"))
        .json()
        .unwrap();
    assert_eq!(names(&page["items"]), ["beta", "gamma", "bad-a", "bad-z"]);
    assert_eq!(page["total"], 5);
    assert_eq!(page["has_more"], false);
}

#[test]
fn query_rejects_invalid_inputs_and_cursors_bound_to_other_filters() {
    let f = Fixture::new();
    for name in ["alpha", "beta"] {
        f.add(
            name,
            WorkspaceStatus::Pending,
            "2026-12-05T00:00:00Z",
            &["api"],
        );
    }
    let daemon = f.daemon();
    let page = daemon.get("/workspace-query?limit=1").json().unwrap();
    let cursor = page["next_cursor"].as_str().unwrap();
    for suffix in [
        "limit=0".to_string(),
        "limit=-1".to_string(),
        "limit=not-a-number".to_string(),
        "limit=99999999999999999999999999999999999".to_string(),
        "status=unknown".to_string(),
        "future_filter=ignored".to_string(),
        "unassigned=yes".to_string(),
        "cursor=broken".to_string(),
        "cursor=wq1_ab0".to_string(),
        format!("cursor={cursor}&status=done"),
        format!("cursor={cursor}&repo=api"),
        format!("cursor={cursor}&keyword=alpha"),
        format!("cursor={cursor}&unassigned=true"),
    ] {
        let response = daemon.get(&format!("/workspace-query?{suffix}"));
        assert_eq!(response.status, 400, "{suffix}: {}", response.body);
        assert_eq!(response.json().unwrap()["error"]["code"], "bad_request");
    }
}

#[test]
fn query_default_page_size_and_large_limit_are_independent_of_legacy_arrays() {
    let f = Fixture::new();
    for i in 0..35 {
        f.add(
            &format!("item-{i:02}"),
            WorkspaceStatus::Pending,
            "invalid",
            &[],
        );
    }
    let daemon = f.daemon();
    let page = daemon.get("/workspace-query").json().unwrap();
    assert_eq!(page["items"].as_array().unwrap().len(), 30);
    assert_eq!(page["total"], 35);
    assert_eq!(page["has_more"], true);
    let tail = daemon
        .get(&format!(
            "/workspace-query?cursor={}",
            page["next_cursor"].as_str().unwrap()
        ))
        .json()
        .unwrap();
    assert_eq!(
        names(&tail["items"]),
        ["item-30", "item-31", "item-32", "item-33", "item-34"]
    );
    assert_eq!(tail["has_more"], false);
    let page = daemon
        .get(&format!("/workspace-query?limit={}", usize::MAX))
        .json()
        .unwrap();
    assert_eq!(page["items"].as_array().unwrap().len(), 35);
    assert_eq!(page["has_more"], false);
    assert_eq!(
        daemon
            .get("/workspaces")
            .json()
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        35
    );
}

#[test]
fn cli_and_daemon_queries_agree_on_escaped_text_and_cursor_continuation() {
    let f = Fixture::new();
    for name in ["alpha", "beta"] {
        f.add(
            name,
            WorkspaceStatus::Pending,
            "2026-12-05T00:00:00Z",
            &["api"],
        );
        f.text(name, "unrelated", "A+B & 中文");
    }
    let args = [
        "list", "--query", "+b & 中", "--repo", "web,api", "--limit", "1", "--json",
    ];
    let local = f.cli(&args);
    assert!(
        local.status.success(),
        "{}",
        String::from_utf8_lossy(&local.stderr)
    );
    let daemon = f.daemon();
    let remote = f.cli(&args);
    assert!(
        remote.status.success(),
        "{}",
        String::from_utf8_lossy(&remote.stderr)
    );
    assert_eq!(local.stdout, remote.stdout);
    let page: Value = serde_json::from_slice(&remote.stdout).unwrap();
    let cursor = page["next_cursor"].as_str().unwrap();
    let output = f.cli(&[
        "list", "--query", "+B & 中", "--repo", "api,web", "--cursor", cursor, "--json",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let page: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(names(&page["items"]), ["beta"]);
    assert_eq!(page["has_more"], false);
    drop(daemon);
}
