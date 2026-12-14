use serde::Serialize;
use std::sync::Mutex;
use tauri::{
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
};
type CommandResult = Result<(), String>;

pub(super) const LABEL: &str = "tray-menu";
const PREPARE: &str = "tray-menu-prepare";

// Logical dimensions shared with the CSS panels.
const PAD: i32 = 10;
const GAP: i32 = 4;
const SUB_WIDTH: i32 = 176;
const HEIGHT: i32 = 261;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
enum Side {
    Left,
    Right,
    Overlay,
}

#[derive(Clone, Copy)]
struct Bounds {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

fn place(
    work: Bounds,
    cursor: PhysicalPosition<f64>,
    scale: f64,
    width: i32,
    context: bool,
) -> (Bounds, Side) {
    let px = |value| (f64::from(value) * scale).round() as i32;
    let pad = px(PAD);
    let main = px(width).min((work.width - pad * 2).max(1));
    let side_width = px(SUB_WIDTH + GAP);
    let height = (px(if context { HEIGHT - 68 } else { HEIGHT }) + pad * 2).min(work.height);
    let right = work.x + work.width;
    let bottom = work.y + work.height;
    let x = cursor.x.round() as i32;
    let y = cursor.y.round() as i32;
    let main_left = (if x + main + pad < right { x } else { x - main })
        .clamp(work.x + pad, (right - main - pad).max(work.x + pad));
    let (side, left, panel_width) = if main_left + main + side_width + pad <= right {
        (Side::Right, main_left, main + side_width)
    } else if main_left - side_width - pad >= work.x {
        (Side::Left, main_left - side_width, main + side_width)
    } else {
        (Side::Overlay, main_left, main)
    };
    let top = if y + height - pad <= bottom {
        y - pad
    } else {
        y - height + pad
    };
    (
        Bounds {
            x: left - pad,
            y: top.clamp(work.y, bottom - height),
            width: (panel_width + pad * 2).min(work.width),
            height,
        },
        side,
    )
}

#[derive(Clone, Copy, Serialize)]
struct MenuView {
    context: bool,
    #[cfg(windows)]
    startup: Option<crate::startup::Mode>,
    ticket: u32,
    width: i32,
    side: Side,
}

#[derive(Default)]
pub(super) struct Popup(Mutex<PopupState>);

#[derive(Default)]
struct PopupState {
    ready: bool,
    ticket: u32,
    pending: Option<(MenuView, Bounds)>,
    shown: bool,
}

fn prepare(app: &AppHandle, cursor: PhysicalPosition<f64>, context: bool) -> tauri::Result<()> {
    let Some(window) = app.get_webview_window(LABEL) else {
        return Ok(());
    };
    let Some(monitor) = window
        .monitor_from_point(cursor.x, cursor.y)?
        .or(window.primary_monitor()?)
    else {
        return Ok(());
    };
    let work = monitor.work_area();
    let width = 192;
    let (bounds, side) = place(
        Bounds {
            x: work.position.x,
            y: work.position.y,
            width: work.size.width as i32,
            height: work.size.height as i32,
        },
        cursor,
        monitor.scale_factor(),
        width,
        context,
    );
    let popup = app.state::<Popup>();
    let mut state = popup.0.lock().unwrap();
    state.ticket = state.ticket.wrapping_add(1);
    let view = MenuView {
        context,
        #[cfg(windows)]
        startup: crate::startup::current().ok(),
        ticket: state.ticket,
        width,
        side,
    };
    state.pending = Some((view, bounds));
    let ready = state.ready;
    drop(state);
    if ready {
        window.emit_to(tauri::EventTarget::webview_window(LABEL), PREPARE, view)?;
    }
    Ok(())
}

#[tauri::command]
pub(super) fn context_menu(window: WebviewWindow) -> tauri::Result<()> {
    if matches!(window.label(), "main" | "mini") {
        prepare(window.app_handle(), window.cursor_position()?, true)?;
    }
    Ok(())
}

fn verify(window: &WebviewWindow) -> CommandResult {
    if window.label() == LABEL {
        Ok(())
    } else {
        Err("Tray commands require the tray window.".into())
    }
}

#[tauri::command]
pub(super) fn tray_ready(window: WebviewWindow, popup: tauri::State<'_, Popup>) -> CommandResult {
    verify(&window)?;
    let mut state = popup.0.lock().unwrap();
    state.ready = true;
    let pending = state.pending.map(|(view, _)| view);
    drop(state);
    if let Some(view) = pending {
        window
            .emit_to(tauri::EventTarget::webview_window(LABEL), PREPARE, view)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub(super) fn tray_present(
    window: WebviewWindow,
    popup: tauri::State<'_, Popup>,
    ticket: u32,
) -> CommandResult {
    verify(&window)?;
    let mut state = popup.0.lock().unwrap();
    let Some((view, bounds)) = state.pending else {
        return Ok(());
    };
    if view.ticket != ticket {
        return Ok(());
    }
    state.shown = true;
    drop(state);
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        window.set_position(PhysicalPosition::new(bounds.x, bounds.y))?;
        window.set_size(tauri::PhysicalSize::new(
            bounds.width as u32,
            bounds.height as u32,
        ))?;
        window.show()?;
        window.set_focus()?;
        Ok(())
    })();
    if let Err(error) = result {
        close(window.app_handle());
        return Err(error.to_string());
    }
    Ok(())
}

pub(super) fn close(app: &AppHandle) {
    let Some(popup) = app.try_state::<Popup>() else {
        return;
    };
    let mut state = popup.0.lock().unwrap();
    state.pending = None;
    let shown = std::mem::take(&mut state.shown);
    drop(state);
    if shown {
        if let Some(window) = app.get_webview_window(LABEL) {
            let _ = window.hide();
        }
    }
}

#[tauri::command]
pub(super) fn tray_action(
    window: WebviewWindow,
    ticket: u32,
    kind: String,
    #[cfg(windows)] value: Option<crate::startup::Mode>,
) -> CommandResult {
    verify(&window)?;
    let app = window.app_handle();
    let popup = app.state::<Popup>();
    let state = popup.0.lock().unwrap();
    if !state.shown || !state.pending.is_some_and(|(view, _)| view.ticket == ticket) {
        return Ok(());
    }
    drop(state);
    #[cfg(windows)]
    if kind == "startup" {
        crate::startup::set(value.ok_or("Missing startup mode")?).map_err(|e| e.to_string())?;
        close(app);
        return Ok(());
    }
    close(app);
    match kind.as_str() {
        "open" | "mini" => super::set_mini(app.clone(), kind == "mini")?,
        "quit" => app.exit(0),
        "dismiss" => (),
        _ => return Err("Invalid tray action".into()),
    }
    Ok(())
}

#[tauri::command]
pub(super) fn sync_language(app: AppHandle, english: bool) -> tauri::Result<()> {
    let title = "yo-monitor";
    if let Some(tray) = app.tray_by_id("main") {
        tray.set_tooltip(Some(title))?;
    }
    if let Some(main) = app.get_webview_window("main") {
        main.set_title(title)?;
    }
    if let Some(bar) = app.get_webview_window("mini") {
        bar.set_title(if english {
            "yo-monitor · Floating Bar"
        } else {
            "yo-monitor · 悬浮条"
        })?;
    }
    Ok(())
}

pub(super) fn build(app: &AppHandle) -> tauri::Result<()> {
    app.manage(Popup::default());
    let popup = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("tray.html".into()))
        .title("yo-monitor")
        .inner_size(392., 281.)
        .visible(false)
        .focused(false)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .disable_drag_drop_handler()
        .build()?;
    let handle = app.clone();
    popup.on_window_event(move |event| match event {
        tauri::WindowEvent::Focused(false) => close(&handle),
        tauri::WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            close(&handle);
        }
        _ => (),
    });
    let mut tray = TrayIconBuilder::with_id("main").tooltip("yo-monitor");
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.on_tray_icon_event(|tray, event| {
        let TrayIconEvent::Click {
            button,
            button_state: MouseButtonState::Up,
            position,
            ..
        } = event
        else {
            return;
        };
        let app = tray.app_handle();
        match button {
            MouseButton::Left => {
                close(app);
                let _ = super::set_mini(app.clone(), false);
            }
            MouseButton::Right => {
                if let Err(error) = prepare(app, position, false) {
                    eprintln!("Tray menu: {error}");
                    let _ = super::set_mini(app.clone(), false);
                }
            }
            _ => {}
        }
    })
    .build(app)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_inside_scaled_work_area_on_both_edges() {
        let work = Bounds {
            x: -1920,
            y: -80,
            width: 1920,
            height: 1040,
        };
        let (left, side) = place(work, PhysicalPosition::new(-1919., -79.), 1.5, 242, false);
        assert!(matches!(side, Side::Right));
        assert_eq!((left.x, left.y), (-1920, -80));

        let (right, side) = place(work, PhysicalPosition::new(-3., 1000.), 1.5, 242, false);
        assert!(matches!(side, Side::Left));
        assert!(right.x + right.width <= 0);
        assert_eq!(right.y + right.height, 960);
    }
}
