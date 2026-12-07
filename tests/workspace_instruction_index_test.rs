use std::fs;

use tempfile::TempDir;
use zootree::config::global::MultiplexerConfig;
use zootree::config::workspace::{RepoEntry, WorkspaceConfig};
use zootree::core::workspace_instruction_index::{self, BOUNDARY_RULE, COMMIT_WORKFLOW_RULE};

fn workspace(temp: &TempDir, repos: &[&str]) -> WorkspaceConfig {
    WorkspaceConfig {
        title: "Instruction indexes".into(),
        name: "calm-river".into(),
        description: String::new(),
        branch: "zootree/calm-river".into(),
        workspace_dir: temp.path().to_string_lossy().into_owned(),
        created_at: "2026-08-26T10:00:00+08:00".into(),
        agent_cli: None,
        multiplexer: MultiplexerConfig::default(),
        multiplexer_state: Default::default(),
        repos: repos
            .iter()
            .map(|name| RepoEntry {
                name: (*name).into(),
                target_branch: Some("main".into()),
            })
            .collect(),
        events: Vec::new(),
    }
}

#[test]
fn sync_writes_agents_index_in_workspace_membership_order() {
    let temp = TempDir::new().unwrap();
    let workspace = workspace(&temp, &["frontend", "backend", "docs"]);
    for repo in ["frontend", "backend", "docs"] {
        fs::create_dir(temp.path().join(repo)).unwrap();
    }
    fs::write(temp.path().join("frontend/AGENTS.md"), "frontend rules").unwrap();
    fs::write(temp.path().join("backend/AGENTS.md"), "backend rules").unwrap();

    workspace_instruction_index::sync(&workspace);

    assert_eq!(
        fs::read_to_string(temp.path().join("AGENTS.md")).unwrap(),
        format!(
            "{BOUNDARY_RULE}\n# Commit workflow\n\n{COMMIT_WORKFLOW_RULE}\n\
- `frontend/`: Target branch `main`.\n\
- `backend/`: Target branch `main`.\n\
- `docs/`: Target branch `main`.\n\n\
# Workspace repository instructions\n\n\
- For work in `frontend/`, read and follow `frontend/AGENTS.md`.\n\
- For work in `backend/`, read and follow `backend/AGENTS.md`.\n"
        )
    );
}

#[test]
fn sync_writes_claude_imports_for_existing_repo_files_only() {
    let temp = TempDir::new().unwrap();
    let workspace = workspace(&temp, &["frontend", "backend", "docs"]);
    for repo in ["frontend", "backend", "docs"] {
        fs::create_dir(temp.path().join(repo)).unwrap();
    }
    fs::write(temp.path().join("frontend/CLAUDE.md"), "frontend rules").unwrap();
    fs::write(temp.path().join("docs/CLAUDE.md"), "docs rules").unwrap();

    workspace_instruction_index::sync(&workspace);

    assert_eq!(
        fs::read_to_string(temp.path().join("CLAUDE.md")).unwrap(),
        format!("{BOUNDARY_RULE}\n@frontend/CLAUDE.md\n@docs/CLAUDE.md\n")
    );
}

#[test]
fn sync_keeps_commit_workflow_without_repository_instruction_files() {
    let temp = TempDir::new().unwrap();
    let workspace = workspace(&temp, &["frontend"]);
    fs::create_dir_all(temp.path().join("frontend/packages/app")).unwrap();
    fs::write(
        temp.path().join("frontend/packages/app/AGENTS.md"),
        "nested rules",
    )
    .unwrap();
    fs::write(temp.path().join("AGENTS.md"), "manual workspace rules").unwrap();
    fs::write(temp.path().join("CLAUDE.md"), "manual workspace rules").unwrap();

    workspace_instruction_index::sync(&workspace);

    assert_eq!(
        fs::read_to_string(temp.path().join("AGENTS.md")).unwrap(),
        format!(
            "{BOUNDARY_RULE}\n# Commit workflow\n\n{COMMIT_WORKFLOW_RULE}\n\
- `frontend/`: Target branch `main`.\n"
        )
    );
    assert_eq!(
        fs::read_to_string(temp.path().join("CLAUDE.md")).unwrap(),
        BOUNDARY_RULE
    );
}

#[test]
fn sync_uses_each_repository_target_branch_instead_of_the_workspace_branch() {
    let temp = TempDir::new().unwrap();
    let mut workspace = workspace(&temp, &["frontend", "backend", "legacy"]);
    workspace.repos[0].target_branch = Some("release/next".into());
    workspace.repos[1].target_branch = Some("develop".into());
    workspace.repos[2].target_branch = None;

    workspace_instruction_index::sync(&workspace);

    let agents = fs::read_to_string(temp.path().join("AGENTS.md")).unwrap();
    assert!(agents.contains("- `frontend/`: Target branch `release/next`."));
    assert!(agents.contains("- `backend/`: Target branch `develop`."));
    assert!(agents.contains(
        "- `legacy/`: Target branch is not recorded; confirm it with the user before rebasing."
    ));
    assert!(!agents.contains("Target branch `zootree/calm-river`"));
    assert!(!agents.contains("Target branch `main`"));
}

#[test]
fn sync_continues_with_claude_when_agents_replace_fails() {
    let temp = TempDir::new().unwrap();
    let workspace = workspace(&temp, &["frontend"]);
    fs::create_dir_all(temp.path().join("frontend")).unwrap();
    fs::write(temp.path().join("frontend/CLAUDE.md"), "frontend rules").unwrap();
    fs::create_dir(temp.path().join("AGENTS.md")).unwrap();

    workspace_instruction_index::sync(&workspace);

    assert_eq!(
        fs::read_to_string(temp.path().join("CLAUDE.md")).unwrap(),
        format!("{BOUNDARY_RULE}\n@frontend/CLAUDE.md\n")
    );
}
