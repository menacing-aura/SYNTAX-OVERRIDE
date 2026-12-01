#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod terminal;

use tauri::webview::PageLoadEvent;
use tauri::{Manager, RunEvent};
use terminal::Terminals;

fn main() {
    tauri::Builder::default()
        .manage(Terminals::default())
        .invoke_handler(tauri::generate_handler![
            terminal::terminal_spawn,
            terminal::terminal_write,
            terminal::terminal_resize,
            terminal::terminal_kill
        ])
        .on_page_load(|webview, payload| {
            // A reload drops the frontend's tabs, so drop the shells behind them too.
            if payload.event() == PageLoadEvent::Started {
                webview.state::<Terminals>().kill_owned_by(webview.label());
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building Syntax Override")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                app.state::<Terminals>().kill_all();
            }
        });
}
