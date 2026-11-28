mod review;
mod scan;
mod test_copy;

pub use review::Reviews;
use review::{Draft, Proposal};
pub(crate) use scan::syntax_errors;
use scan::{Index, Inventory};
use serde::Deserialize;
use std::sync::Mutex;

use crate::{
    background, editor, fix,
    runner::{Runner, Snapshot},
    timeshift,
    workspace::{Workspace, Workspaces},
};
use tauri::{AppHandle, Manager, Webview};

#[derive(Default)]
pub struct Radar(Mutex<Option<Indexed>>);

struct Indexed {
    workspace_id: u64,
    inventory: Inventory,
    index: Index,
}

impl Radar {
    pub fn affected<'a>(
        &self,
        workspace_id: u64,
        paths: impl Iterator<Item = &'a str>,
    ) -> Vec<String> {
        let mut found: std::collections::BTreeSet<String> = paths.map(str::to_owned).collect();
        if let Ok(cache) = self.0.lock() {
            if let Some(cached) = cache
                .as_ref()
                .filter(|cached| cached.workspace_id == workspace_id)
            {
                let mut dependents = std::collections::HashMap::<&str, Vec<&str>>::new();
                for file in &cached.index.files {
                    for dependency in &file.imports {
                        if let Some(target) = dependency.target.as_deref() {
                            dependents.entry(target).or_default().push(&file.path);
                        }
                    }
                }
                let mut pending: Vec<_> = found.iter().cloned().collect();
                while let Some(next) = pending.pop() {
                    for file in dependents.get(next.as_str()).into_iter().flatten() {
                        if found.insert((*file).into()) {
                            pending.push((*file).into());
                        }
                    }
                }
            }
        }
        found.into_iter().collect()
    }

    fn index(
        &self,
        workspace: &Workspace,
        previous: Option<u64>,
        force: bool,
    ) -> Result<Option<Index>, String> {
        let mut cache = self.0.lock().map_err(|_| "Project Radar is unavailable.")?;
        let inventory = scan::inventory(&workspace.root)?;
        if let Some(cached) = cache.as_ref() {
            if !force && cached.workspace_id == workspace.id && inventory == cached.inventory {
                return Ok((previous != Some(cached.index.revision)).then(|| cached.index.clone()));
            }
        }
        let revision = cache.as_ref().map_or(1, |cached| cached.index.revision + 1);
        let index = scan::scan(&workspace.root, &inventory, revision);
        *cache = Some(Indexed {
            workspace_id: workspace.id,
            inventory,
            index: index.clone(),
        });
        Ok(Some(index))
    }
}

#[tauri::command]
pub async fn radar_scan(
    caller: Webview,
    app: AppHandle,
    workspace_id: u64,
    previous: Option<u64>,
    force: bool,
) -> Result<Option<Index>, String> {
    editor(&caller)?;
    background(move || {
        let workspace = app.state::<Workspaces>().get(workspace_id)?;
        app.state::<Radar>().index(&workspace, previous, force)
    })
    .await
}

#[tauri::command]
pub async fn radar_prepare(
    caller: Webview,
    app: AppHandle,
    workspace_id: u64,
    instruction: String,
    paths: Vec<String>,
) -> Result<Draft, String> {
    editor(&caller)?;
    background(move || {
        let workspace = app.state::<Workspaces>().get(workspace_id)?;
        app.state::<Reviews>()
            .prepare(&workspace, instruction, paths)
    })
    .await
}

#[tauri::command]
pub async fn radar_generate(
    caller: Webview,
    app: AppHandle,
    workspace_id: u64,
    id: u64,
    api_key: String,
) -> Result<Proposal, String> {
    editor(&caller)?;
    let workspace = app.state::<Workspaces>().get(workspace_id)?;
    let draft = app.state::<Reviews>().draft(&workspace, id)?;
    let proposal = review::generate(&draft, &api_key).await?;
    app.state::<Workspaces>().edit(workspace_id, |current| {
        app.state::<Reviews>().record(current, &draft, proposal)
    })
}

#[tauri::command]
pub async fn radar_cancel(
    caller: Webview,
    app: AppHandle,
    workspace_id: u64,
    id: u64,
) -> Result<(), String> {
    editor(&caller)?;
    background(move || {
        let workspace = app.state::<Workspaces>().get(workspace_id)?;
        app.state::<Reviews>().cancel(&workspace, id)
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TestAction {
    Start,
    Status,
    Stop,
}

#[tauri::command]
pub async fn radar_tests(
    caller: Webview,
    app: AppHandle,
    workspace_id: u64,
    id: u64,
    action: TestAction,
) -> Result<Snapshot, String> {
    editor(&caller)?;
    background(move || {
        let workspace = app.state::<Workspaces>().get(workspace_id)?;
        let reviews = app.state::<Reviews>();
        match action {
            TestAction::Start => reviews.start_tests(&workspace, id),
            TestAction::Status => reviews.test_status(&workspace, id, false),
            TestAction::Stop => reviews.test_status(&workspace, id, true),
        }
    })
    .await
}

#[tauri::command]
pub async fn radar_finish(
    caller: Webview,
    app: AppHandle,
    workspace_id: u64,
    id: u64,
    approve: bool,
) -> Result<(), String> {
    editor(&caller)?;
    background(move || {
        app.state::<Workspaces>().edit(workspace_id, |workspace| {
            app.state::<Reviews>()
                .finish(workspace, id, approve, |proposal, tests| {
                    let actual_run = app
                        .state::<Runner>()
                        .snapshot()
                        .ok()
                        .filter(|run| run.workspace_id == Some(workspace.id));
                    let evidence = timeshift::Evidence {
                        title: proposal.summary.clone(),
                        prompt: proposal.prompt.clone(),
                        model: fix::MODEL.into(),
                        tests: timeshift::outcome(tests, true),
                        run: actual_run
                            .as_ref()
                            .and_then(|run| timeshift::outcome(run, false)),
                        affected: app.state::<Radar>().affected(
                            workspace.id,
                            proposal.edits.iter().map(|edit| edit.path.as_str()),
                        ),
                    };
                    app.state::<timeshift::Timeline>().override_files(
                        workspace,
                        evidence,
                        &proposal.changes(),
                    )
                })
        })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refreshes_changed_projects_without_resending_unchanged_graphs() {
        let folder = tempfile::tempdir().unwrap();
        let workspace = Workspace {
            root: folder.path().canonicalize().unwrap(),
            id: 1,
        };
        let radar = Radar::default();
        let first = radar.index(&workspace, None, false).unwrap().unwrap();
        assert!(radar
            .index(&workspace, Some(first.revision), false)
            .unwrap()
            .is_none());
        std::fs::write(
            workspace.root.join("added.ts"),
            "export function exists() {}",
        )
        .unwrap();
        let next = radar
            .index(&workspace, Some(first.revision), false)
            .unwrap()
            .unwrap();
        assert!(next.revision > first.revision);
        assert_eq!(next.files[0].path, "added.ts");
    }
}
