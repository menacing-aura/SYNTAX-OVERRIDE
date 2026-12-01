#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod fix;
mod preview;
mod project;
mod radar;
mod runner;
mod static_server;
mod terminal;
mod timeshift;
mod workspace;

use fix::{FixContext, FixProposal};
use preview::{Bounds, Preview};
use runner::{Runner, Snapshot};
use tauri::menu::{MenuBuilder, MenuItemBuilder, SubmenuBuilder};
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Emitter, EventTarget, Manager, RunEvent, Webview};
use terminal::Terminals;
use tauri_plugin_dialog::DialogExt;
use workspace::{Entry, WorkspaceInfo, Workspaces};

fn editor(caller: &Webview) -> Result<(), String> {
    if caller.label() == "main" {
        Ok(())
    } else {
        Err("IDE commands are available only to the editor.".into())
    }
}

async fn background<T: Send + 'static>(
    task: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn ide_open_folder(caller: Webview, app: AppHandle) -> Result<Option<WorkspaceInfo>, String> {
    editor(&caller)?;
    background(move || {
        let Some(selection) = app
            .dialog()
            .file()
            .set_title("Open project folder")
            .blocking_pick_folder()
        else {
            return Ok(None);
        };
        let path = selection.into_path().map_err(|err| err.to_string())?;
        app.state::<Runner>().stop()?;
        app.state::<Preview>().discard();
        app.state::<radar::Reviews>().reset()?;
        app.state::<Workspaces>().open(&path).map(Some)
    })
    .await
}

#[tauri::command]
async fn ide_list_files(
    caller: Webview,
    app: AppHandle,
    workspace_id: u64,
    path: String,
) -> Result<Vec<Entry>, String> {
    editor(&caller)?;
    background(move || {
        workspace::entries(&app.state::<Workspaces>().get(workspace_id)?.root, &path)
    })
    .await
}

#[tauri::command]
async fn ide_read_file(
    caller: Webview,
    app: AppHandle,
    workspace_id: u64,
    path: String,
) -> Result<String, String> {
    editor(&caller)?;
    background(move || {
        workspace::read_editor(&app.state::<Workspaces>().get(workspace_id)?.root, &path)
    })
    .await
}

#[tauri::command]
async fn ide_save_file(
    caller: Webview,
    app: AppHandle,
    workspace_id: u64,
    path: String,
    expected: String,
    text: String,
    attribution: Option<timeshift::Attribution>,
) -> Result<(), String> {
    editor(&caller)?;
    background(move || {
        app.state::<Workspaces>().edit(workspace_id, |selected| {
            let Some(attribution) = attribution else {
                return workspace::save(&selected.root, &path, &expected, &text);
            };
            let run = app.state::<Runner>().snapshot().ok().filter(|run| {
                run.workspace_id == Some(selected.id)
                    && attribution.run_id.is_none_or(|id| run.run_id == id)
            });
            let evidence = timeshift::Evidence {
                title: attribution.title,
                prompt: attribution.prompt,
                model: if attribution.local {
                    "Built-in preset"
                } else {
                    fix::MODEL
                }
                .into(),
                tests: None,
                run: run.as_ref().and_then(|run| timeshift::outcome(run, false)),
                affected: app
                    .state::<radar::Radar>()
                    .affected(selected.id, std::iter::once(path.as_str())),
            };
            app.state::<timeshift::Timeline>().override_files(
                selected,
                evidence,
                &[workspace::Change {
                    path: &path,
                    before: &expected,
                    after: &text,
                }],
            )
        })
    })
    .await
}

#[tauri::command]
async fn run_start(
    caller: Webview,
    app: AppHandle,
    workspace_id: u64,
    restart: bool,
) -> Result<Snapshot, String> {
    editor(&caller)?;
    background(move || {
        let workspace = app.state::<Workspaces>().get(workspace_id)?;
        let run = app.state::<Runner>().start(&workspace, restart)?;
        app.state::<Preview>().discard();
        Ok(run)
    })
    .await
}

#[tauri::command]
async fn run_snapshot(caller: Webview, app: AppHandle) -> Result<Snapshot, String> {
    editor(&caller)?;
    background(move || app.state::<Runner>().snapshot()).await
}

#[tauri::command]
async fn run_stop(caller: Webview, app: AppHandle) -> Result<Snapshot, String> {
    editor(&caller)?;
    background(move || {
        app.state::<Preview>().discard();
        app.state::<Runner>().stop()
    })
    .await
}

#[tauri::command]
async fn run_clear(caller: Webview, app: AppHandle) -> Result<Snapshot, String> {
    editor(&caller)?;
    background(move || app.state::<Runner>().clear()).await
}

#[tauri::command]
async fn preview_sync(
    caller: Webview,
    app: AppHandle,
    run_id: u64,
    sequence: u64,
    bounds: Option<Bounds>,
) -> Result<(), String> {
    editor(&caller)?;
    background(move || app.state::<Preview>().sync(&app, run_id, sequence, bounds)).await
}

#[tauri::command]
async fn preview_refresh(caller: Webview, app: AppHandle, run_id: u64) -> Result<(), String> {
    editor(&caller)?;
    background(move || app.state::<Preview>().reload(run_id)).await
}

#[tauri::command]
async fn preview_open_browser(caller: Webview, app: AppHandle, run_id: u64) -> Result<(), String> {
    editor(&caller)?;
    background(move || app.state::<Preview>().open(&app.state::<Runner>(), run_id)).await
}

#[tauri::command]
async fn prepare_fix(
    caller: Webview,
    app: AppHandle,
    workspace_id: u64,
    path: Option<String>,
    text: String,
) -> Result<FixContext, String> {
    editor(&caller)?;
    background(move || {
        let workspace = app.state::<Workspaces>().get(workspace_id)?;
        let run = app.state::<Runner>().snapshot()?;
        if run.workspace_id != Some(workspace.id) {
            return Err("Open the workspace from the failed run.".into());
        }
        fix::prepare(&workspace.root, &run, path.as_deref(), &text)
    })
    .await
}

#[tauri::command]
async fn suggest_fix(
    caller: Webview,
    app: AppHandle,
    context: FixContext,
    api_key: String,
) -> Result<FixProposal, String> {
    editor(&caller)?;
    app.state::<Workspaces>().get(context.workspace_id)?;
    fix::check_context(&context, &app.state::<Runner>().snapshot()?)?;
    fix::request(context, &api_key).await
}

const SHORTCUTS: [(&str, &str, &str); 4] = [
    ("run", "Run Project", "Ctrl+Enter"),
    ("restart", "Restart Project", "Ctrl+Shift+Enter"),
    ("preview", "Open Preview", "Ctrl+Shift+P"),
    ("stop", "Stop Process", "Ctrl+Shift+X"),
];

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Workspaces::default())
        .manage(Runner::default())
        .manage(Preview::default())
        .manage(radar::Radar::default())
        .manage(radar::Reviews::default())
        .manage(Terminals::default())
        .setup(|app| {
            let history = app
                .path()
                .app_local_data_dir()?
                .join("timeshift")
                .join("v1");
            app.manage(timeshift::Timeline::new(history));
            let mut menu = SubmenuBuilder::new(app, "Run");
            for (id, label, shortcut) in SHORTCUTS {
                menu = menu.item(
                    &MenuItemBuilder::with_id(id, label)
                        .accelerator(shortcut)
                        .build(app)?,
                );
            }
            app.set_menu(MenuBuilder::new(app).item(&menu.build()?).build()?)?;
            Ok(())
        })
        .on_menu_event(|app, event| {
            if SHORTCUTS.iter().any(|(id, _, _)| event.id() == *id) {
                let _ = app.emit_to(
                    EventTarget::webview("main"),
                    "run-center:shortcut",
                    event.id().as_ref(),
                );
            }
        })
        .invoke_handler(tauri::generate_handler![
            ide_open_folder,
            ide_list_files,
            ide_read_file,
            ide_save_file,
            run_start,
            run_snapshot,
            run_stop,
            run_clear,
            preview_sync,
            preview_refresh,
            preview_open_browser,
            prepare_fix,
            suggest_fix,
            radar::radar_scan,
            radar::radar_prepare,
            radar::radar_generate,
            radar::radar_cancel,
            radar::radar_tests,
            radar::radar_finish,
            timeshift::timeshift_entries,
            timeshift::timeshift_inspect,
            timeshift::timeshift_file,
            timeshift::timeshift_prepare,
            timeshift::timeshift_apply,
            timeshift::timeshift_branch,
            terminal::terminal_spawn,
            terminal::terminal_write,
            terminal::terminal_resize,
            terminal::terminal_kill
        ])
        .on_page_load(|webview, payload| {
            // A reload drops the frontend's terminal tabs, so drop the shells behind them too.
            if payload.event() == PageLoadEvent::Started {
                webview.state::<Terminals>().kill_owned_by(webview.label());
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building Syntax Override")
        .run(|app, event| {
            if matches!(event, RunEvent::Exit) {
                let _ = app.state::<Runner>().stop();
                let _ = app.state::<radar::Reviews>().reset();
                app.state::<Terminals>().kill_all();
            }
        });
}
