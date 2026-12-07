//! Read-only Workspace display queries. Full-list lifecycle reads stay separate.
use crate::config::workspace::{WorkspaceStatus, WorkspaceWithStatus};
use crate::config::ConfigManager;
use anyhow::Result;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::cmp::Ordering;

#[derive(Debug, Clone)]
pub struct WorkspaceQueryRequest {
    pub statuses: Vec<WorkspaceStatus>,
    pub repos: Vec<String>,
    pub keyword: String,
    pub unassigned: bool,
    pub limit: usize,
    pub cursor: Option<String>,
}

impl Default for WorkspaceQueryRequest {
    fn default() -> Self {
        Self {
            statuses: Vec::new(),
            repos: Vec::new(),
            keyword: String::new(),
            unassigned: false,
            limit: 30,
            cursor: None,
        }
    }
}

#[derive(Debug)]
pub struct WorkspaceQueryPage {
    pub items: Vec<WorkspaceWithStatus>,
    pub total: usize,
    pub next_cursor: Option<String>,
    pub has_more: bool,
}

#[derive(Debug)]
pub struct InvalidWorkspaceQuery(pub String);

impl std::fmt::Display for InvalidWorkspaceQuery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for InvalidWorkspaceQuery {}

fn invalid(message: &str) -> anyhow::Error {
    InvalidWorkspaceQuery(message.into()).into()
}

#[derive(Serialize)]
struct Filter {
    statuses: Vec<String>,
    repos: Vec<String>,
    keyword: String,
    unassigned: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Position {
    created_at: Option<DateTime<Utc>>,
    name: String,
}

impl Position {
    fn compare(&self, other: &Self) -> Ordering {
        other
            .created_at
            .cmp(&self.created_at)
            .then_with(|| self.name.cmp(&other.name))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    filter: String,
    after: Position,
}

fn encode_cursor(cursor: &Cursor) -> Result<String> {
    let bytes = serde_json::to_vec(cursor)?;
    let encoded: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!("wq1_{encoded}"))
}

fn decode_cursor(value: &str) -> Result<Cursor> {
    let malformed = || invalid("invalid workspace query cursor");
    let encoded = value.strip_prefix("wq1_").ok_or_else(malformed)?;
    let (pairs, remainder) = encoded.as_bytes().as_chunks::<2>();
    if !remainder.is_empty() || !encoded.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(malformed());
    }
    let bytes = pairs
        .iter()
        .map(|&[hi, lo]| {
            let hi = (hi as char).to_digit(16).unwrap() as u8;
            let lo = (lo as char).to_digit(16).unwrap() as u8;
            (hi << 4) | lo
        })
        .collect::<Vec<_>>();
    serde_json::from_slice(&bytes).map_err(|_| malformed())
}

/// Filter, order by absolute creation time (invalid times last), then page.
/// Cursors bind the normalized filters, not the page size or a frozen snapshot.
pub fn query_workspaces(
    mgr: &ConfigManager,
    request: &WorkspaceQueryRequest,
) -> Result<WorkspaceQueryPage> {
    if request.limit == 0 {
        return Err(invalid("workspace query limit must be a positive integer"));
    }
    let mut statuses = request.statuses.clone();
    if statuses.is_empty() {
        statuses = vec![WorkspaceStatus::Pending, WorkspaceStatus::InProgress];
    }
    statuses.sort_by_key(WorkspaceStatus::as_str);
    statuses.dedup();
    let mut repos: Vec<_> = request
        .repos
        .iter()
        .map(|repo| repo.trim().to_string())
        .filter(|repo| !repo.is_empty())
        .collect();
    repos.sort();
    repos.dedup();
    let filter = Filter {
        statuses: statuses.iter().map(|s| s.as_str().to_string()).collect(),
        repos,
        keyword: request.keyword.trim().to_lowercase(),
        unassigned: request.unassigned,
    };
    let filter_key = format!("{:x}", Sha256::digest(serde_json::to_vec(&filter)?));
    let after = request.cursor.as_deref().map(decode_cursor).transpose()?;
    if after.as_ref().is_some_and(|c| c.filter != filter_key) {
        return Err(invalid("workspace query cursor does not match the filters"));
    }
    let mut entries: Vec<_> = mgr
        .list_workspaces_with_status(Some(&statuses))?
        .into_iter()
        .filter(|entry| {
            let ws = &entry.config;
            let repo_matches = (filter.repos.is_empty() && !filter.unassigned)
                || (filter.unassigned && ws.repos.is_empty())
                || ws
                    .repos
                    .iter()
                    .any(|repo| filter.repos.contains(&repo.name));
            repo_matches
                && (filter.keyword.is_empty()
                    || [&ws.title, &ws.name, &ws.description]
                        .iter()
                        .any(|value| value.to_lowercase().contains(&filter.keyword)))
        })
        .map(|entry| {
            let position = Position {
                created_at: DateTime::parse_from_rfc3339(&entry.config.created_at)
                    .ok()
                    .map(|date| date.with_timezone(&Utc)),
                name: entry.config.name.clone(),
            };
            (position, entry)
        })
        .collect();
    entries.sort_by(|(a, _), (b, _)| a.compare(b));
    let total = entries.len();
    let mut remaining = entries.into_iter().filter(|(position, _)| {
        after
            .as_ref()
            .is_none_or(|c| position.compare(&c.after).is_gt())
    });
    let selected: Vec<_> = remaining.by_ref().take(request.limit).collect();
    let has_more = remaining.next().is_some();
    let next_cursor = if has_more {
        let (position, _) = selected.last().expect("a positive limit selects a page");
        Some(encode_cursor(&Cursor {
            filter: filter_key,
            after: Position {
                created_at: position.created_at,
                name: position.name.clone(),
            },
        })?)
    } else {
        None
    };
    Ok(WorkspaceQueryPage {
        items: selected.into_iter().map(|(_, entry)| entry).collect(),
        total,
        next_cursor,
        has_more,
    })
}
