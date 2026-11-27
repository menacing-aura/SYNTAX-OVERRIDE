use crate::runner::Runner;
use serde::Deserialize;
use std::sync::Mutex;
use tauri::{
    webview::{NewWindowResponse, WebviewBuilder},
    AppHandle, LogicalPosition, LogicalSize, Manager, Url, Webview, WebviewUrl,
};

#[derive(Deserialize)]
pub struct Bounds {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

struct Surface {
    run_id: u64,
    origin: Url,
    view: Webview,
}

#[derive(Default)]
struct Layout {
    sequence: u64,
    surface: Option<Surface>,
}

#[derive(Default)]
pub struct Preview(Mutex<Layout>);

pub fn loopback(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && matches!(url.host_str(), Some("127.0.0.1" | "[::1]"))
        && url.port().is_some()
        && url.username().is_empty()
        && url.password().is_none()
}

fn matches_origin(expected: &Url, actual: &Url) -> bool {
    loopback(actual) && expected.origin() == actual.origin()
}

#[cfg(target_os = "linux")]
fn place(
    view: &Webview,
    position: LogicalPosition<f64>,
    size: LogicalSize<f64>,
    viewport_width: f64,
) -> Result<(), String> {
    use gtk::prelude::*;
    use std::{sync::mpsc, time::Duration};

    let (result, placed) = mpsc::sync_channel(1);
    view.with_webview(move |platform| {
        let child = platform.inner();
        let attach = || -> Result<(), &'static str> {
            let left = position.x.round() as i32;
            let right = (position.x + size.width).round() as i32;
            child.set_size_request(1, size.height.round() as i32);
            child.set_margin_start(left);
            child.set_margin_end((viewport_width.round() as i32 - right).max(0));
            child.set_margin_top(position.y.round() as i32);
            let parent = child.parent().ok_or("Preview has no native container.")?;
            if parent.is::<gtk::Overlay>() {
                return Ok(());
            }

            // Tauri packs GTK child webviews into a vertical box. Keep the editor at
            // full size and position the preview over the reserved viewport instead.
            let column = parent
                .downcast::<gtk::Box>()
                .map_err(|_| "Unsupported preview container.")?;
            let children = column.children();
            let overlay = if let Some(overlay) = children
                .iter()
                .find_map(|widget| widget.downcast_ref::<gtk::Overlay>())
            {
                overlay.clone()
            } else {
                let editor = children
                    .into_iter()
                    .find(|widget| {
                        widget.type_() == child.type_()
                            && widget != child.upcast_ref::<gtk::Widget>()
                    })
                    .ok_or("Could not locate the editor viewport.")?;
                let overlay = gtk::Overlay::new();
                column.remove(&editor);
                overlay.add(&editor);
                column.pack_start(&overlay, true, true, 0);
                overlay.show();
                overlay
            };
            column.remove(&child);
            child.set_halign(gtk::Align::Fill);
            child.set_valign(gtk::Align::Start);
            child.set_direction(gtk::TextDirection::Ltr);
            overlay.add_overlay(&child);
            Ok(())
        };
        let _ = result.send(attach());
    })
    .map_err(|error| error.to_string())?;
    placed
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| "Could not position the native preview.")?
        .map_err(str::to_owned)
}

#[cfg(not(target_os = "linux"))]
fn place(
    view: &Webview,
    position: LogicalPosition<f64>,
    size: LogicalSize<f64>,
    _viewport_width: f64,
) -> Result<(), String> {
    view.set_bounds(tauri::Rect {
        position: position.into(),
        size: size.into(),
    })
    .map_err(|error| error.to_string())
}

impl Preview {
    pub fn discard(&self) {
        if let Ok(mut layout) = self.0.lock() {
            if let Some(surface) = layout.surface.take() {
                let _ = surface.view.close();
            }
        }
    }

    pub fn sync(
        &self,
        app: &AppHandle,
        run_id: u64,
        sequence: u64,
        bounds: Option<Bounds>,
    ) -> Result<(), String> {
        let mut layout = self.0.lock().map_err(|_| "Preview is unavailable.")?;
        if sequence <= layout.sequence {
            return Ok(());
        }
        layout.sequence = sequence;

        let current = app.state::<Runner>().snapshot()?;
        let url = current
            .preview_url
            .as_deref()
            .and_then(|value| Url::parse(value).ok())
            .filter(loopback);
        let url = url.filter(|_| current.run_id == run_id);
        if layout.surface.as_ref().is_some_and(|surface| {
            url.as_ref()
                .is_none_or(|url| surface.run_id != run_id || !matches_origin(url, &surface.origin))
        }) {
            if let Some(surface) = layout.surface.take() {
                let _ = surface.view.close();
            }
        }

        let (Some(bounds), Some(url)) = (bounds, url) else {
            if let Some(surface) = &layout.surface {
                surface.view.hide().map_err(|err| err.to_string())?;
            }
            return Ok(());
        };
        let owner = app.get_window("main").ok_or("The IDE window is closed.")?;
        let scale = owner.scale_factor().map_err(|err| err.to_string())?;
        let viewport = owner
            .inner_size()
            .map_err(|err| err.to_string())?
            .to_logical::<f64>(scale);
        let values = [bounds.x, bounds.y, bounds.width, bounds.height];
        if values.iter().any(|n| !n.is_finite() || *n < 0.0)
            || bounds.width < 1.0
            || bounds.height < 1.0
            || bounds.x + bounds.width > viewport.width + 2.0
            || bounds.y + bounds.height > viewport.height + 2.0
        {
            return Err("Preview area is outside the IDE window.".into());
        }
        let position = LogicalPosition::new(bounds.x, bounds.y);
        let size = LogicalSize::new(bounds.width, bounds.height);
        if let Some(surface) = &layout.surface {
            place(&surface.view, position, size, viewport.width)?;
            surface.view.show().map_err(|err| err.to_string())?;
        } else {
            let allowed_origin = url.clone();
            let builder = WebviewBuilder::new(
                format!("preview-{run_id}-{sequence}"),
                WebviewUrl::External(url.clone()),
            )
            .incognito(true)
            .disable_drag_drop_handler()
            .on_navigation(move |destination| matches_origin(&allowed_origin, destination))
            .on_new_window(|_, _| NewWindowResponse::Deny)
            .on_download(|_, _| false);
            let view = owner
                .add_child(builder, position, size)
                .map_err(|err| err.to_string())?;
            if let Err(error) = place(&view, position, size, viewport.width) {
                let _ = view.close();
                return Err(error);
            }
            view.show().map_err(|err| err.to_string())?;
            layout.surface = Some(Surface {
                run_id,
                origin: url,
                view,
            });
        }
        Ok(())
    }

    pub fn reload(&self, run_id: u64) -> Result<(), String> {
        let layout = self.0.lock().map_err(|_| "Preview is unavailable.")?;
        let surface = layout
            .surface
            .as_ref()
            .filter(|surface| surface.run_id == run_id)
            .ok_or("Open a running preview first.")?;
        surface.view.reload().map_err(|err| err.to_string())
    }

    pub fn open(&self, runner: &Runner, run_id: u64) -> Result<(), String> {
        let current = runner.snapshot()?;
        let running = (current.run_id == run_id)
            .then_some(current.preview_url)
            .flatten()
            .and_then(|value| Url::parse(&value).ok())
            .filter(loopback)
            .ok_or("This run has no available local web server.")?;
        let layout = self.0.lock().map_err(|_| "Preview is unavailable.")?;
        let path = layout
            .surface
            .as_ref()
            .filter(|surface| surface.run_id == run_id)
            .and_then(|surface| surface.view.url().ok())
            .filter(|url| matches_origin(&running, url))
            .unwrap_or(running);
        opener::open(path.as_str()).map_err(|err| err.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_stays_on_the_current_loopback_origin() {
        let running = Url::parse("http://127.0.0.1:5173/").unwrap();
        for destination in [
            "http://example.test:5173",
            "http://127.0.0.1:5174",
            "https://127.0.0.1:5173",
            "http://user@127.0.0.1:5173",
            "tauri://localhost",
        ] {
            assert!(!matches_origin(&running, &Url::parse(destination).unwrap()));
        }
        assert!(matches_origin(
            &running,
            &Url::parse("http://127.0.0.1:5173/team").unwrap()
        ));
    }
}
