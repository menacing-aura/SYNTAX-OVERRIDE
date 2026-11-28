mod files;
mod store;

use crate::{
    background, editor, radar,
    runner::{Snapshot as Run, Status},
    workspace::{self, Workspace, Workspaces},
};
use files::Edit;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use similar::{ChangeTag, TextDiff};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use store::{digest, Snapshot, Store};
use tauri::{AppHandle, Manager, Webview};
use tauri_plugin_dialog::DialogExt;
use uuid::Uuid;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Override,
    Restore,
    Undo,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Outcome {
    status: String,
    command: Option<String>,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Metrics {
    added_lines: usize,
    removed_lines: usize,
    changed_files: usize,
    dependencies_added: usize,
    errors_fixed: usize,
    errors_introduced: usize,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    id: String,
    timestamp: u64,
    kind: Kind,
    title: String,
    prompt: Option<String>,
    model: Option<String>,
    tests: Option<Outcome>,
    run: Option<Outcome>,
    affected: Vec<String>,
    metrics: Metrics,
    limited: bool,
    interrupted: bool,
}

#[derive(Deserialize, Serialize)]
struct Checkpoint {
    entry: Entry,
    before: Snapshot,
    after: Snapshot,
    edited: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attribution {
    pub prompt: String,
    pub title: String,
    pub local: bool,
    pub run_id: Option<u64>,
}

pub struct Evidence {
    pub title: String,
    pub prompt: String,
    pub model: String,
    pub tests: Option<Outcome>,
    pub run: Option<Outcome>,
    pub affected: Vec<String>,
}

pub fn outcome(run: &Run, tests: bool) -> Option<Outcome> {
    let status = match run.status {
        Status::Idle => return None,
        Status::Exited if tests => "Passed",
        Status::Exited => "Finished",
        Status::Failed => "Failed",
        Status::Running => "Running",
        Status::Stopped => "Stopped",
    };
    Some(Outcome {
        status: status.to_owned(),
        command: run.command.clone(),
    })
}

#[derive(Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum View {
    Change { id: String },
    Snapshot { id: String, before: bool },
    Compare { from: String, to: String },
    Prepared { id: String },
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Recovery {
    Restore,
    Undo,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileRow {
    path: String,
    status: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Inspection {
    files: Vec<FileRow>,
    metrics: Metrics,
    limited: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDiff {
    before: Option<String>,
    after: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Prepared {
    id: String,
    title: String,
    inspection: Inspection,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Branch {
    path: String,
    files: usize,
    limited: bool,
}

struct Plan {
    id: String,
    workspace_id: u64,
    workspace_root: PathBuf,
    kind: Kind,
    title: String,
    edits: Vec<Edit>,
    // Compare the entire managed state again before a full restore.
    base: Option<Snapshot>,
    limited: bool,
}

pub struct Timeline {
    directory: PathBuf,
    pending: Mutex<Option<Plan>>,
}

fn timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn focused(text: &str, limit: usize) -> String {
    text.trim().chars().take(limit).collect()
}

fn delta_paths(before: &Snapshot, after: &Snapshot) -> BTreeSet<String> {
    before
        .files
        .keys()
        .chain(after.files.keys())
        .filter(|path| before.files.get(*path) != after.files.get(*path))
        .cloned()
        .collect()
}

fn pair(
    store: &Store,
    before: &Snapshot,
    after: &Snapshot,
    path: &str,
) -> Result<FileDiff, String> {
    if !workspace::visible_relative(Path::new(path))
        || path.is_empty()
        || !(before.files.contains_key(path) || after.files.contains_key(path))
    {
        return Err("This file is outside the selected checkpoint.".into());
    }
    Ok(FileDiff {
        before: before
            .files
            .get(path)
            .map(|hash| store.text(hash))
            .transpose()?,
        after: after
            .files
            .get(path)
            .map(|hash| store.text(hash))
            .transpose()?,
    })
}

fn derive(
    store: &Store,
    before: &Snapshot,
    after: &Snapshot,
    capture_only: bool,
) -> Result<Vec<Edit>, String> {
    delta_paths(before, after)
        .into_iter()
        .filter(|path| !capture_only || after.files.contains_key(path))
        .map(|path| {
            let change = pair(store, before, after, &path)?;
            Ok(Edit {
                path,
                before: change.before,
                after: change.after,
            })
        })
        .collect()
}

fn status(before: bool, after: bool) -> &'static str {
    match (before, after) {
        (false, true) => "added",
        (true, false) => "deleted",
        _ => "modified",
    }
}

fn edit_rows(edits: &[Edit]) -> Vec<FileRow> {
    edits
        .iter()
        .map(|edit| FileRow {
            path: edit.path.clone(),
            status: status(edit.before.is_some(), edit.after.is_some()),
        })
        .collect()
}

fn diff_rows(before: &Snapshot, after: &Snapshot) -> Vec<FileRow> {
    delta_paths(before, after)
        .into_iter()
        .map(|path| FileRow {
            status: status(
                before.files.contains_key(&path),
                after.files.contains_key(&path),
            ),
            path,
        })
        .collect()
}

fn dependencies(path: &str, body: &str) -> BTreeSet<String> {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name {
        "package.json" => {
            let Ok(config) = serde_json::from_str::<Value>(body) else {
                return BTreeSet::new();
            };
            [
                "dependencies",
                "devDependencies",
                "optionalDependencies",
                "peerDependencies",
            ]
            .into_iter()
            .flat_map(|key| {
                config[key]
                    .as_object()
                    .into_iter()
                    .flat_map(|obj| obj.keys().cloned())
            })
            .collect()
        }
        "requirements.txt" => requirements(body.lines()),
        "pyproject.toml" => {
            let Ok(config) = toml::from_str::<toml::Value>(body) else {
                return BTreeSet::new();
            };
            let project = config
                .get("project")
                .and_then(|value| value.get("dependencies"));
            requirements(
                project
                    .and_then(toml::Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(toml::Value::as_str),
            )
        }
        "Cargo.toml" => {
            let Ok(config) = toml::from_str::<toml::Value>(body) else {
                return BTreeSet::new();
            };
            ["dependencies", "dev-dependencies", "build-dependencies"]
                .into_iter()
                .flat_map(|key| {
                    config
                        .get(key)
                        .and_then(toml::Value::as_table)
                        .into_iter()
                        .flat_map(|obj| obj.keys().cloned())
                })
                .collect()
        }
        _ => BTreeSet::new(),
    }
}

fn requirements<'a>(rows: impl Iterator<Item = &'a str>) -> BTreeSet<String> {
    rows.map(|row| {
        row.trim()
            .split(|c: char| c.is_whitespace() || "[<>!=;~@".contains(c))
            .next()
            .unwrap_or("")
    })
    .filter(|name| {
        name.as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
    })
    .map(str::to_lowercase)
    .collect()
}

fn metrics(edits: &[Edit]) -> Metrics {
    let mut totals = Metrics {
        changed_files: edits.len(),
        ..Metrics::default()
    };
    for edit in edits {
        let before = edit.before.as_deref().unwrap_or_default();
        let after = edit.after.as_deref().unwrap_or_default();
        let diff = TextDiff::configure()
            .timeout(Duration::from_millis(45))
            .diff_lines(before, after);
        for change in diff.iter_all_changes() {
            match change.tag() {
                ChangeTag::Insert => totals.added_lines += 1,
                ChangeTag::Delete => totals.removed_lines += 1,
                ChangeTag::Equal => (),
            }
        }
        let old = dependencies(&edit.path, before);
        let new = dependencies(&edit.path, after);
        totals.dependencies_added += new.difference(&old).count();
        let old = radar::syntax_errors(&edit.path, before);
        let new = radar::syntax_errors(&edit.path, after);
        totals.errors_fixed += old.saturating_sub(new);
        totals.errors_introduced += new.saturating_sub(old);
    }
    totals
}

fn apply_to_snapshot(store: &Store, before: &Snapshot, edits: &[Edit]) -> Result<Snapshot, String> {
    let mut after = before.clone();
    for edit in edits {
        let expected = edit.before.as_ref().map(|value| digest(value.as_bytes()));
        if before.files.get(&edit.path) != expected.as_ref() {
            return Err(format!(
                "{} changed since you opened this review. Prepare it again.",
                edit.path
            ));
        }
        if let Some(text) = &edit.after {
            after.files.insert(edit.path.clone(), store.put(text)?);
        } else {
            after.files.remove(&edit.path);
        }
    }
    Ok(after)
}

fn new_entry(kind: Kind, title: &str, metrics: Metrics) -> Entry {
    Entry {
        id: Uuid::new_v4().to_string(),
        timestamp: timestamp(),
        kind,
        title: focused(title, 180),
        prompt: None,
        model: None,
        tests: None,
        run: None,
        affected: Vec::new(),
        metrics,
        limited: false,
        interrupted: false,
    }
}

fn record(
    store: &Store,
    before: Snapshot,
    after: Snapshot,
    mut entry: Entry,
    edits: &[Edit],
    apply: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    entry.limited = before.limited || after.limited;
    let id = entry.id.clone();
    let checkpoint = Checkpoint {
        entry,
        before,
        after,
        edited: edits.iter().map(|e| e.path.clone()).collect(),
    };
    // Keep the recovery data on disk before touching any workspace path.
    store.begin(&checkpoint)?;
    apply()?;
    // An interrupted rename is reconciled against the actual files next time Timeline opens.
    let _ = store.finish(&id);
    Ok(())
}

fn reconcile(store: &Store, root: &Path) -> Result<(), String> {
    for mut entry in store.pending_entries()? {
        let current = entry
            .edited
            .iter()
            .map(|path| {
                (
                    path,
                    files::current(root, path)
                        .map(|text| text.map(|value| digest(value.as_bytes()))),
                )
            })
            .collect::<Vec<_>>();
        let is = |state: &Snapshot| {
            current.iter().all(|(path, result)| {
                result
                    .as_ref()
                    .is_ok_and(|hash| state.files.get(*path) == hash.as_ref())
            })
        };
        if is(&entry.after) {
            store.finish(&entry.entry.id)?;
        } else if is(&entry.before) {
            store.discard_pending(&entry.entry.id)?;
        } else {
            let required = current
                .iter()
                .filter(|(_, result)| result.is_ok())
                .map(|(path, _)| (*path).clone())
                .collect();
            entry.after = store.capture(root, &required)?;
            entry.after.limited |= current.iter().any(|(_, result)| result.is_err());
            entry.entry.interrupted = true;
            entry.entry.limited = entry.before.limited || entry.after.limited;
            let edits = derive(store, &entry.before, &entry.after, entry.after.limited)?;
            entry.entry.metrics = metrics(&edits);
            entry.edited = edits.into_iter().map(|e| e.path).collect();
            store.recover(&entry)?;
        }
    }
    Ok(())
}

fn reverse(
    base: Option<String>,
    current: Option<String>,
    old: Option<String>,
) -> Result<Option<String>, ()> {
    if current == base {
        return Ok(old);
    }
    if current == old {
        return Ok(current);
    }
    match (base, current, old) {
        (Some(base), Some(current), Some(old)) => diffy::merge(&base, &current, &old)
            .map(Some)
            .map_err(|_| ()),
        _ => Err(()),
    }
}

impl Timeline {
    pub fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            pending: Mutex::new(None),
        }
    }

    fn store(&self, workspace: &Workspace) -> Result<Store, String> {
        let store = Store::open(&self.directory, &workspace.root)?;
        reconcile(&store, &workspace.root)?;
        Ok(store)
    }

    pub fn override_files(
        &self,
        workspace: &Workspace,
        evidence: Evidence,
        changes: &[workspace::Change<'_>],
    ) -> Result<(), String> {
        if changes.is_empty() {
            return Ok(());
        }
        let store = self.store(workspace)?;
        let edits = changes
            .iter()
            .map(|change| {
                let path = workspace::resolve(&workspace.root, change.path)?;
                let path = path
                    .strip_prefix(&workspace.root)
                    .map_err(store::error)?
                    .to_str()
                    .ok_or("This file name cannot be saved in TimeShift.")?;
                Ok(Edit {
                    path: path.replace('\\', "/"),
                    before: Some(change.before.into()),
                    after: Some(change.after.into()),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let required = edits.iter().map(|edit| edit.path.clone()).collect();
        let before = store.capture(&workspace.root, &required)?;
        let after = apply_to_snapshot(&store, &before, &edits)?;
        let mut entry = new_entry(Kind::Override, &evidence.title, metrics(&edits));
        entry.prompt = Some(focused(&evidence.prompt, 4000));
        entry.model = Some(evidence.model);
        entry.tests = evidence.tests;
        entry.run = evidence.run;
        entry.affected = evidence.affected;
        record(&store, before, after, entry, &edits, || {
            workspace::apply(&workspace.root, changes)
        })
    }

    fn entries(&self, workspace: &Workspace) -> Result<Vec<Entry>, String> {
        let store = self.store(workspace)?;
        let mut entries = store.entries()?;
        entries.sort_by(|a, b| b.timestamp.cmp(&a.timestamp).then_with(|| b.id.cmp(&a.id)));
        Ok(entries)
    }

    fn plan<'a>(
        pending: &'a Option<Plan>,
        workspace: &Workspace,
        id: &str,
    ) -> Result<&'a Plan, String> {
        pending
            .as_ref()
            .filter(|review| {
                review.id == id
                    && review.workspace_id == workspace.id
                    && review.workspace_root == workspace.root
            })
            .ok_or_else(|| "This TimeShift review is no longer open.".into())
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Option<Plan>>, String> {
        self.pending
            .lock()
            .map_err(|_| "TimeShift review is unavailable.".into())
    }

    fn inspect(&self, workspace: &Workspace, view: &View) -> Result<Inspection, String> {
        let store = self.store(workspace)?;
        match view {
            View::Change { id } => {
                let point = store.checkpoint(id)?;
                Ok(Inspection {
                    files: diff_rows(&point.before, &point.after),
                    metrics: point.entry.metrics,
                    limited: point.entry.limited,
                })
            }
            View::Snapshot { id, before } => {
                let point = store.checkpoint(id)?;
                let state = if *before { point.before } else { point.after };
                let files = state
                    .files
                    .into_keys()
                    .map(|path| FileRow {
                        path,
                        status: "snapshot",
                    })
                    .collect();
                Ok(Inspection {
                    files,
                    metrics: Metrics::default(),
                    limited: state.limited,
                })
            }
            View::Compare { from, to } => {
                let before = store.checkpoint(from)?.after;
                let after = store.checkpoint(to)?.after;
                let edits = derive(&store, &before, &after, false)?;
                Ok(Inspection {
                    files: edit_rows(&edits),
                    metrics: metrics(&edits),
                    limited: before.limited || after.limited,
                })
            }
            View::Prepared { id } => {
                let pending = self.lock()?;
                let plan = Self::plan(&pending, workspace, id)?;
                Ok(Inspection {
                    files: edit_rows(&plan.edits),
                    metrics: metrics(&plan.edits),
                    limited: plan.limited,
                })
            }
        }
    }

    fn file(&self, workspace: &Workspace, view: &View, path: &str) -> Result<FileDiff, String> {
        let store = self.store(workspace)?;
        match view {
            View::Change { id } => {
                let point = store.checkpoint(id)?;
                pair(&store, &point.before, &point.after, path)
            }
            View::Snapshot { id, before } => {
                let point = store.checkpoint(id)?;
                let selected = if *before { point.before } else { point.after };
                pair(&store, &Snapshot::default(), &selected, path)
            }
            View::Compare { from, to } => pair(
                &store,
                &store.checkpoint(from)?.after,
                &store.checkpoint(to)?.after,
                path,
            ),
            View::Prepared { id } => {
                let pending = self.lock()?;
                let edit = Self::plan(&pending, workspace, id)?
                    .edits
                    .iter()
                    .find(|edit| edit.path == path)
                    .ok_or("This file is outside the selected review.")?;
                Ok(FileDiff {
                    before: edit.before.clone(),
                    after: edit.after.clone(),
                })
            }
        }
    }

    fn prepare(
        &self,
        workspace: &Workspace,
        id: &str,
        recovery: Recovery,
        before: bool,
    ) -> Result<Prepared, String> {
        let store = self.store(workspace)?;
        let point = store.checkpoint(id)?;
        let (kind, title, edits, base, limited) = match recovery {
            Recovery::Restore => {
                let target = if before { &point.before } else { &point.after };
                let required = target.files.keys().cloned().collect();
                let current = store.capture(&workspace.root, &required)?;
                let limited = current.limited || target.limited;
                let edits = derive(&store, &current, target, limited)?;
                let state = if before { "before" } else { "after" };
                (
                    Kind::Restore,
                    format!("Restore the state {state} {}", point.entry.title),
                    edits,
                    Some(current),
                    limited,
                )
            }
            Recovery::Undo => {
                let mut edits = Vec::new();
                let mut conflicts = Vec::new();
                for path in &point.edited {
                    let first = pair(&store, &point.before, &point.after, path)?;
                    let current = files::current(&workspace.root, path)?;
                    match reverse(first.after, current.clone(), first.before) {
                        Ok(after) if after != current => edits.push(Edit {
                            path: path.clone(),
                            before: current,
                            after,
                        }),
                        Ok(_) => (),
                        Err(()) => conflicts.push(path.as_str()),
                    }
                }
                if !conflicts.is_empty() {
                    return Err(format!("Undo overlaps later changes in {}. Open the saved diff to review those edits.", conflicts.join(", ")));
                }
                (
                    Kind::Undo,
                    format!("Undo {}", point.entry.title),
                    edits,
                    None,
                    false,
                )
            }
        };
        let id = Uuid::new_v4().to_string();
        let inspection = Inspection {
            files: edit_rows(&edits),
            metrics: metrics(&edits),
            limited,
        };
        *self.lock()? = Some(Plan {
            id: id.clone(),
            workspace_id: workspace.id,
            workspace_root: workspace.root.clone(),
            kind,
            title: title.clone(),
            edits,
            base,
            limited,
        });
        Ok(Prepared {
            id,
            title,
            inspection,
        })
    }

    fn apply(&self, workspace: &Workspace, id: &str) -> Result<Vec<FileRow>, String> {
        let store = self.store(workspace)?;
        let mut pending = self.lock()?;
        let plan = Self::plan(&pending, workspace, id)?;
        if plan.edits.is_empty() {
            return Err("This review has no file changes.".into());
        }
        let required = plan
            .edits
            .iter()
            .map(|edit| edit.path.clone())
            .chain(
                plan.base
                    .iter()
                    .flat_map(|snapshot| snapshot.files.keys().cloned()),
            )
            .collect();
        let before = store.capture(&workspace.root, &required)?;
        if plan
            .base
            .as_ref()
            .is_some_and(|state| state.files != before.files || state.limited != before.limited)
        {
            return Err(
                "The project changed after you opened the restore preview. Prepare it again."
                    .into(),
            );
        }
        let after = apply_to_snapshot(&store, &before, &plan.edits)?;
        let entry = new_entry(plan.kind, &plan.title, metrics(&plan.edits));
        record(&store, before, after, entry, &plan.edits, || {
            files::apply(&workspace.root, &plan.edits)
        })?;
        let rows = edit_rows(&plan.edits);
        *pending = None;
        Ok(rows)
    }

    fn branch(
        &self,
        workspace: &Workspace,
        id: &str,
        before: bool,
        parent: &Path,
        name: &str,
    ) -> Result<Branch, String> {
        if !valid_branch(name) {
            return Err("Use a folder name with letters, numbers, hyphens, or underscores.".into());
        }
        let parent = parent.canonicalize().map_err(store::error)?;
        if parent.starts_with(&workspace.root) {
            return Err("Choose a parent directory outside the open project.".into());
        }
        let store = self.store(workspace)?;
        let point = store.checkpoint(id)?;
        let target = if before { &point.before } else { &point.after };
        let edits = derive(&store, &Snapshot::default(), target, false)?;
        let path = parent.join(name);
        fs::create_dir(&path)
            .map_err(|err| format!("Could not create the experiment folder: {err}"))?;
        if let Err(err) = files::apply(&path, &edits) {
            let _ = fs::remove_dir(&path);
            return Err(err);
        }
        Ok(Branch {
            path: path.to_string_lossy().into_owned(),
            files: edits.len(),
            limited: target.limited,
        })
    }
}

fn valid_branch(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[tauri::command]
pub async fn timeshift_entries(
    caller: Webview,
    app: AppHandle,
    workspace_id: u64,
) -> Result<Vec<Entry>, String> {
    editor(&caller)?;
    background(move || {
        let workspace = app.state::<Workspaces>().get(workspace_id)?;
        app.state::<Timeline>().entries(&workspace)
    })
    .await
}

#[tauri::command]
pub async fn timeshift_inspect(
    caller: Webview,
    app: AppHandle,
    workspace_id: u64,
    view: View,
) -> Result<Inspection, String> {
    editor(&caller)?;
    background(move || {
        let workspace = app.state::<Workspaces>().get(workspace_id)?;
        app.state::<Timeline>().inspect(&workspace, &view)
    })
    .await
}

#[tauri::command]
pub async fn timeshift_file(
    caller: Webview,
    app: AppHandle,
    workspace_id: u64,
    view: View,
    path: String,
) -> Result<FileDiff, String> {
    editor(&caller)?;
    background(move || {
        let workspace = app.state::<Workspaces>().get(workspace_id)?;
        app.state::<Timeline>().file(&workspace, &view, &path)
    })
    .await
}

#[tauri::command]
pub async fn timeshift_prepare(
    caller: Webview,
    app: AppHandle,
    workspace_id: u64,
    id: String,
    recovery: Recovery,
    before: bool,
) -> Result<Prepared, String> {
    editor(&caller)?;
    background(move || {
        let workspace = app.state::<Workspaces>().get(workspace_id)?;
        app.state::<Timeline>()
            .prepare(&workspace, &id, recovery, before)
    })
    .await
}

#[tauri::command]
pub async fn timeshift_apply(
    caller: Webview,
    app: AppHandle,
    workspace_id: u64,
    id: String,
) -> Result<Vec<FileRow>, String> {
    editor(&caller)?;
    background(move || {
        app.state::<Workspaces>().edit(workspace_id, |workspace| {
            app.state::<Timeline>().apply(workspace, &id)
        })
    })
    .await
}

#[tauri::command]
pub async fn timeshift_branch(
    caller: Webview,
    app: AppHandle,
    workspace_id: u64,
    id: String,
    before: bool,
    name: String,
) -> Result<Option<Branch>, String> {
    editor(&caller)?;
    background(move || {
        if !valid_branch(&name) {
            return Err("Use a folder name with letters, numbers, hyphens, or underscores.".into());
        }
        let workspace = app.state::<Workspaces>().get(workspace_id)?;
        let Some(selection) = app
            .dialog()
            .file()
            .set_title("Choose an experiment parent folder")
            .blocking_pick_folder()
        else {
            return Ok(None);
        };
        // If the project changed while the native dialog was open, leave the destination alone.
        app.state::<Workspaces>().get(workspace_id)?;
        let parent = selection.into_path().map_err(store::error)?;
        app.state::<Timeline>()
            .branch(&workspace, &id, before, &parent, &name)
            .map(Some)
    })
    .await
}

#[cfg(test)]
mod tests;
