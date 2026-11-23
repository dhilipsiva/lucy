use super::{checks, *};
use crate::self_model::{Measurement, Policy, ResultKind, grouped};
use crate::store::Store;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

fn location(check: &Check) -> Option<&str> {
    match check {
        Check::FileExists { path }
        | Check::FileSha256 { path, .. }
        | Check::JsonEquals { path, .. } => Some(path),
        _ => None,
    }
}

// A complete bounded directory listing can establish absence. An incomplete listing cannot.
fn siblings(root: &Path, path: &str) -> Option<(bool, Vec<String>)> {
    checks::path(root, path).ok()?;
    let parent = Path::new(path).parent()?;
    let filename = Path::new(path).file_name()?;
    let dir = if parent.as_os_str().is_empty() {
        root.to_path_buf()
    } else {
        checks::path(root, parent.to_str()?).ok()?
    };
    let mut names = vec![];
    let mut present = false;
    for (i, entry) in std::fs::read_dir(dir).ok()?.enumerate() {
        if i >= 64 {
            return None;
        }
        let entry = entry.ok()?;
        present |= entry.file_name() == filename;
        if !entry.file_type().ok()?.is_file() {
            continue;
        }
        let name = parent.join(entry.file_name()).to_str()?.to_owned();
        if name != path
            && Path::new(&name).extension() == Path::new(path).extension()
            && checks::path(root, &name).is_ok()
        {
            names.push(name);
        }
    }
    names.sort();
    Some((present, names))
}

fn alternate(check: &Check, path: String) -> Option<Check> {
    match check {
        Check::FileSha256 { sha256, .. } => Some(Check::FileSha256 {
            path,
            sha256: sha256.clone(),
        }),
        Check::JsonEquals {
            pointer, expected, ..
        } => Some(Check::JsonEquals {
            path,
            pointer: pointer.clone(),
            expected: expected.clone(),
        }),
        _ => None,
    }
}

pub(super) fn read(
    store: &Store,
    workspace: &Path,
    task: &Task,
    session: &str,
    event: &str,
    input: &handoff::Resume,
    deadline: Instant,
) -> Result<Value> {
    if !task
        .definition
        .criteria
        .iter()
        .any(|c| location(&c.check).is_some())
    {
        return Ok(json!([]));
    }
    let session_digest = grouped::session_digest(&task.scope.source, session);
    let model_identity = match input.model_identity.clone() {
        Some(id @ grouped::ModelIdentity::Known { .. }) => id,
        _ => grouped::ModelIdentity::Unavailable { session_digest },
    };
    let group = grouped::Group {
        source: task.scope.source.clone(),
        measurement: Measurement::Reported,
        capability: "resume-evidence-read".into(),
        conditions: grouped::Conditions {
            workspace: task.scope.workspace.clone(),
            method: "cli-resume-file-v1".into(),
            model_identity,
            implementation: study::implementation()?,
            environment: hash(&(
                std::env::consts::OS,
                std::env::consts::ARCH,
                &task.definition.environment,
            )),
        },
    };
    let deadline = deadline.min(Instant::now() + std::time::Duration::from_secs(5));
    let time_left = || {
        deadline
            .saturating_duration_since(Instant::now())
            .as_millis() as u64
    };
    let mut results = vec![];
    for criterion in &task.definition.criteria {
        let Some(path) = location(&criterion.check) else {
            continue;
        };
        if time_left() == 0 {
            break;
        }
        let attempt = hash(&(&task.id, session, event, path));
        let prior = grouped::History::read(store)?;
        let previous = prior
            .predictions
            .values()
            .find(|p| p.metadata.get("attempt") == Some(&attempt));
        let (forecast, retry) = match previous {
            Some(p) => {
                if p.group() != group {
                    return Err("resume event reused under different conditions".into());
                }
                (p.clone(), true)
            }
            None => (
                grouped::predict(
                    store,
                    group.clone(),
                    session,
                    "The original evidence file can be read.",
                    BTreeMap::from([("attempt".to_owned(), attempt)]),
                )?,
                false,
            ),
        };
        let inspect_first = input.inspect_parent || forecast.policy == Policy::InspectFirst;
        let mut lookups = 0;
        let listed = if inspect_first {
            lookups += 1;
            siblings(workspace, path)
        } else {
            None
        };
        let absent = listed.as_ref().is_some_and(|(present, _)| !*present);
        let (verdict, readable, reason) = if absent {
            (
                Some(if matches!(criterion.check, Check::FileExists { .. }) {
                    Verdict::Failure
                } else {
                    Verdict::Inconclusive
                }),
                Some(false),
                "absent_from_directory".to_owned(),
            )
        } else {
            lookups += 1;
            let (v, e) = checks::preview(store, workspace, &criterion.check, time_left());
            let readable = if e.files.contains_key(path) {
                Some(true)
            } else if e.missing_files.iter().any(|s| s == path)
                || e.reason == "artifact_unavailable"
            {
                Some(false)
            } else {
                None
            };
            (Some(v), readable, e.reason)
        };
        let observed = if let Some(o) = prior.observations.get(&format!("outcome-{}", forecast.id))
        {
            o.clone()
        } else {
            let kind = match (retry, readable) {
                (false, Some(true)) => ResultKind::Success,
                (false, Some(false)) => ResultKind::Failure,
                _ => ResultKind::Inconclusive,
            };
            grouped::observe(
                store,
                &forecast.id,
                kind,
                if retry {
                    "Prior attempt interrupted before its result was recorded."
                } else {
                    "CLI inspected the frozen source path; this outcome measures readability."
                },
            )?
        };
        let mut candidates = vec![];
        if readable == Some(false)
            && let Some((_, items)) = listed
        {
            for name in items {
                if time_left() == 0 {
                    break;
                }
                let Some(other) = alternate(&criterion.check, name.clone()) else {
                    break;
                };
                lookups += 1;
                if checks::preview(store, workspace, &other, time_left()).0 == Verdict::Success {
                    candidates.push(name);
                }
            }
        }
        results.push(json!({"criterion":criterion.id,"path":path,"readable":readable,"current_verdict":verdict,
            "reason":reason,"prediction":forecast.id,"outcome":observed.id,"recorded_result":observed.result,
            "basis":forecast.basis.len(),"policy":forecast.policy,"retried_event":retry,
            "inspected_parent":inspect_first,"matching_siblings":candidates,"lookups":lookups}));
    }
    Ok(json!(results))
}
