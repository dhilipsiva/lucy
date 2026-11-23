//! Owner-local CLI handoffs. A journal survives its conversation; its permissions do not.
use super::{checks, *};
use crate::store::{Store, digest, plain, save};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const LEASE_MS: u64 = 15 * 60 * 1000;

#[derive(Serialize, Deserialize)]
struct Lease {
    owner: String,
    expires_ms: u64,
}

fn lease_path(store: &Store, task: &str) -> PathBuf {
    store
        .root()
        .join("resume-leases")
        .join(digest(task.as_bytes()))
}

fn lease(store: &Store, task: &str) -> Result<Option<Lease>> {
    let path = lease_path(store, task);
    plain(path.parent().ok_or("invalid lease directory")?)?;
    plain(&path)?;
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

fn owner(source: &str, session: &str) -> Result<String> {
    if !bounded(source) || !bounded(session) {
        return Err("resume requires the actual source and session".into());
    }
    Ok(hash(&(source, session)))
}

fn save_lease(store: &Store, task: &str, lease: Lease) -> Result<()> {
    save(
        &lease_path(store, task),
        &serde_json::to_vec(&lease).map_err(|e| e.to_string())?,
    )
}
fn renew(store: &Store, task: &str, owner: String) -> Result<()> {
    save_lease(
        store,
        task,
        Lease {
            owner,
            expires_ms: now()?.saturating_add(LEASE_MS),
        },
    )
}

/// Called under the store's exclusive lock, including immediately before run reserves an action.
pub(super) fn guard(store: &Store, task: &str, caller: Option<(&str, &str)>) -> Result<()> {
    let Some(current) = lease(store, task)? else {
        return Ok(());
    };
    let (source, session) = caller.ok_or("attached task requires --source and --session")?;
    let who = owner(source, session)?;
    if current.owner != who || current.expires_ms <= now()? {
        return Err("task attachment is unavailable to this session; request a handoff".into());
    }
    renew(store, task, who)
}

pub(super) fn release(store: &Store, task: &str, source: &str, session: &str) -> Result<Value> {
    if let Some(current) = lease(store, task)? {
        if current.owner != owner(source, session)? {
            return Err("task is attached to another session".into());
        }
        // Keep the attachment requirement after release. Older never-attached tasks
        // retain their original CLI calling convention.
        save_lease(
            store,
            task,
            Lease {
                owner: current.owner,
                expires_ms: 0,
            },
        )?;
    }
    Ok(json!({"released":true}))
}

pub(crate) fn scoped<'a>(
    history: &'a History,
    id: &str,
    workspace: &Path,
    source: &str,
) -> Result<&'a Task> {
    let scope = workspace_digest(workspace)?;
    history
        .task(id)
        .ok()
        .filter(|t| {
            t.scope.observer == Observer::Cli
                && t.scope.source == source
                && t.scope.workspace == scope
        })
        .ok_or_else(|| "no matching task".into())
}

fn choices(history: &History, workspace: &Path, source: &str) -> Result<Vec<String>> {
    let scope = workspace_digest(workspace)?;
    let mut found = vec![];
    for e in history.entries.values() {
        if let Event::Begin { task } = &e.event
            && task.scope.observer == Observer::Cli
            && task.scope.source == source
            && task.scope.workspace == scope
            && history.outcome(&task.id).is_none()
        {
            found.push((e.at_ms, task.id.clone()));
        }
    }
    found.sort_by(|a, b| b.cmp(a));
    Ok(found.into_iter().map(|(_, id)| id).collect())
}

fn describe(store: &Store, history: &History, workspace: &Path, task: &Task) -> Result<Value> {
    let checks = history.latest_checks(&task.id);
    let usage = history.usage(&task.id);
    let remaining_ms = task
        .definition
        .budget
        .active_ms
        .saturating_sub(usage.active_ms);
    let remaining_steps = task.definition.budget.steps.saturating_sub(usage.steps);
    let started = Instant::now();
    let time_left = || {
        remaining_ms
            .min(5000)
            .saturating_sub(started.elapsed().as_millis() as u64)
    };
    let mut last_verified = None;
    let mut last_sequence = None;
    let mut criteria = Vec::new();
    let mut next = None;
    for c in &task.definition.criteria {
        let mut row = json!({"criterion":c.id, "description":c.description, "check":c.check, "status":"unchecked"});
        if let Some(e) = checks.get(&c.id)
            && let Event::Checked {
                verdict, evidence, ..
            } = &e.event
        {
            let fresh =
                time_left() > 0 && checks::fresh(store, workspace, &c.check, evidence, time_left());
            row["status"] = if fresh {
                json!(verdict)
            } else {
                json!("stale")
            };
            row["receipt"] = json!(e.id);
            row["checked_at_ms"] = json!(e.at_ms);
            row["recorded_verdict"] = json!(verdict);
            row["evidence"] = json!(evidence);
            if fresh && *verdict == Verdict::Success && last_sequence.is_none_or(|s| e.sequence > s)
            {
                last_verified = Some(row.clone());
                last_sequence = Some(e.sequence);
            }
        }
        if usage.pending_actions > 0 {
            let (verdict, evidence) = checks::preview(store, workspace, &c.check, time_left());
            row["current_effect"] = json!({"verdict":verdict,"evidence":evidence});
        }
        if row["status"] != "success" && next.is_none() {
            let kind = if matches!(c.check, Check::Reported { .. }) {
                "needs_evidence"
            } else {
                "check"
            };
            next = Some(json!({"kind":kind,"criterion":c.id}));
        }
        criteria.push(row);
    }
    let mut next = next.unwrap_or_else(|| json!({"kind":"finish"}));
    let state = if let Some(outcome) = history.outcome(&task.id) {
        next = json!({"kind":"none", "outcome":outcome.event});
        "finished"
    } else if usage.pending_actions > 0 {
        next =
            json!({"kind":"inspect_effect","execution_outcome":"unknown","automatic_replay":false});
        "unresolved"
    } else {
        if remaining_ms == 0 || (remaining_steps == 0 && next["kind"] != "finish") {
            next = json!({"kind":"finish","reason":"budget_exhausted"});
        }
        "open"
    };
    Ok(
        json!({"state":state,"task":task.id,"title":task.definition.title,"last_verified":last_verified,
        "criteria":criteria,"next":next,"usage":usage,"remaining":{"steps":remaining_steps,"active_ms":remaining_ms}}),
    )
}

pub(crate) fn view(
    store: &Store,
    workspace: &Path,
    source: &str,
    id: Option<&str>,
) -> Result<Value> {
    let history = History::read(store)?;
    let ids = if let Some(id) = id {
        vec![scoped(&history, id, workspace, source)?.id.clone()]
    } else {
        choices(&history, workspace, source)?
    };
    match ids.as_slice() {
        [] => Ok(json!({"state":"none","choices":[], "next":{"kind":"none"},
            "finding":"No unfinished task matches this source and workspace."})),
        [id] => describe(store, &history, workspace, history.task(id)?),
        _ => {
            let choices: Vec<_> = ids
                .iter()
                .map(|id| {
                    let t = history.task(id)?;
                    Ok(json!({"task":id,"title":t.definition.title}))
                })
                .collect::<Result<_>>()?;
            Ok(
                json!({"state":"choose","choices":choices,"next":{"kind":"choose_task"},
                "finding":"Several unfinished tasks match. A selection is needed to continue."}),
            )
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Resume {
    pub task: Option<String>,
    pub event: Option<String>,
    pub model_identity: Option<crate::self_model::grouped::ModelIdentity>,
    #[serde(default)]
    pub inspect_parent: bool,
}

pub(super) fn resume(
    store: &Store,
    workspace: &Path,
    source: &str,
    session: &str,
    input: Resume,
) -> Result<Value> {
    let started = Instant::now();
    let who = owner(source, session)?;
    let mut result = view(store, workspace, source, input.task.as_deref())?;
    let Some(id) = result["task"].as_str().map(str::to_owned) else {
        return Ok(result);
    };
    if result["state"] == "finished" {
        return Err("only an open task can resume".into());
    }
    if let Some(current) = lease(store, &id)?
        && current.owner != who
        && current.expires_ms > now()?
    {
        return Err("task is attached to another session".into());
    }
    if input.event.as_ref().is_some_and(|s| !bounded(s)) {
        return Err("invalid resume event".into());
    }
    if result["state"] == "open"
        && result["remaining"]["steps"].as_u64().unwrap_or(0) > 0
        && result["remaining"]["active_ms"].as_u64().unwrap_or(0) > 0
    {
        let history = History::read(store)?;
        let task = history.task(&id)?;
        let checkpoint = history
            .rows(&id)
            .into_iter()
            .rev()
            .find(|e| !matches!(e.event, Event::Overhead { .. }))
            .ok_or("missing task receipt")?
            .id
            .clone();
        let remaining = result["remaining"]["active_ms"].as_u64().unwrap_or(0);
        let checks = super::recovery_files::read(
            store,
            workspace,
            task,
            session,
            input.event.as_deref().unwrap_or(&checkpoint),
            &input,
            started + Duration::from_millis(remaining),
        );
        let elapsed = started.elapsed().as_millis() as u64;
        overhead(store, &id, "explicit_resume", elapsed)?;
        result["file_checks"] = checks?;
        let used = history.usage(&id).active_ms.saturating_add(elapsed);
        result["usage"]["active_ms"] = json!(used);
        let left = task.definition.budget.active_ms.saturating_sub(used);
        result["remaining"]["active_ms"] = json!(left);
        if left == 0 {
            result["next"] = json!({"kind":"finish","reason":"budget_exhausted"});
        }
    }
    renew(store, &id, who)?;
    result["attached"] = json!(true);
    Ok(result)
}
