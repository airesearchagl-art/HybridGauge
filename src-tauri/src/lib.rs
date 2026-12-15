mod launch;
mod lhm_bridge;
mod monitor;
mod settings;
mod shutdown;
use launch::{LaunchOptions, Rect, View};
use monitor::{FanCommand, Monitor};
use shutdown::MonitorStopper;

use std::sync::mpsc::{self, Sender};
use std::time::Duration;
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, PhysicalSize, RunEvent, State,
    WebviewWindow,
};

pub struct FanControl(pub Sender<FanCommand>);

/// How long exit may wait for the fans to go back to automatic control. The first WMI
/// query after start can take several seconds; normally the wait ends much sooner.
const EXIT_WAIT: Duration = Duration::from_secs(15);

/// The compact view's size when no `--window-rect` is given, and the least it can shrink to.
const COMPACT_SIZE: LogicalSize<f64> = LogicalSize { width: 440.0, height: 680.0 };
const COMPACT_MIN_SIZE: LogicalSize<f64> = LogicalSize { width: 360.0, height: 320.0 };

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// The window starts hidden (tauri.conf.json) so it can be sized and moved before it is seen.
/// It is shown whatever happens here: the fans must never be driven by an app nobody can see.
fn prepare_main_window(app: &AppHandle, launch: &LaunchOptions) {
    let Some(window) = app.get_webview_window("main") else { return };

    let monitors: Vec<Rect> = window
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| Rect {
            x:      m.position().x,
            y:      m.position().y,
            width:  m.size().width,
            height: m.size().height,
        })
        .collect();
    let rect = launch.window_rect.filter(|r| {
        let on_screen = launch::is_on_screen(r, &monitors);
        if !on_screen {
            eprintln!("[HybridGauge] --window-rect is on no monitor; using the default placement");
        }
        on_screen
    });

    if launch.view == View::Compact {
        // Before any resize: the full view's minimum would keep the window from shrinking.
        log_window_error("min size", window.set_min_size(Some(COMPACT_MIN_SIZE)));
        if rect.is_none() {
            log_window_error("size", window.set_size(COMPACT_SIZE));
            log_window_error("center", window.center());
        }
    }
    if let Some(rect) = rect {
        log_window_error("window rect", apply_outer_rect(&window, rect));
    }

    log_window_error("show", window.show());
    let _ = window.set_focus();
}

/// Puts the outer frame on `rect`, as Win32 `GetWindowRect` measures it. Tauri sizes the
/// inside of the window, so the frame is measured after the move: it can differ per monitor.
fn apply_outer_rect(window: &WebviewWindow, rect: Rect) -> tauri::Result<()> {
    window.set_position(PhysicalPosition::new(rect.x, rect.y))?;
    let (outer, inner) = (window.outer_size()?, window.inner_size()?);
    let width = rect.width.saturating_sub(outer.width.saturating_sub(inner.width)).max(1);
    let height = rect.height.saturating_sub(outer.height.saturating_sub(inner.height)).max(1);
    window.set_size(PhysicalSize::new(width, height))
}

fn log_window_error(what: &str, result: tauri::Result<()>) {
    if let Err(e) = result {
        eprintln!("[HybridGauge] Window {what} failed: {e}");
    }
}

#[tauri::command]
fn launch_view(launch: State<LaunchOptions>) -> View {
    launch.view
}

/// "戻る" in the compact view: the same as closing the window, so on exit the fans go back
/// to automatic control. Async, so the close runs from the event loop like a click on ×.
#[tauri::command]
async fn close_window(window: WebviewWindow) -> Result<(), String> {
    window.close().map_err(|e| e.to_string())
}

#[tauri::command]
fn set_fan_speed(
    ctrl: State<FanControl>,
    index: u32,
    speed: Option<u32>,
) -> Result<(), String> {
    ctrl.0
        .send(FanCommand::Set { index, speed })
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn set_amd_fan_speed(
    ctrl: State<FanControl>,
    index: usize,
    speed: Option<u32>,
) -> Result<(), String> {
    ctrl.0
        .send(FanCommand::SetAmd { index, speed })
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn set_optimization_mode(active: bool) {
    eprintln!(
        "[HybridGauge] Optimization {}",
        if active { "Active" } else { "Inactive" }
    );
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let (fan_tx, fan_rx) = mpsc::channel::<FanCommand>();
    let (stopper, stop_token) = shutdown::stop_pair();
    let launch = launch::from_env();

    tauri::Builder::default()
        // Must stay first: a second instance exits here, before it can touch the fans.
        // Its launch options are not passed on: the running window stays as it is.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main_window(app)))
        .plugin(tauri_plugin_opener::init())
        .manage(FanControl(fan_tx))
        .manage(stopper)
        .manage(launch)
        .setup(move |app| {
            prepare_main_window(app.handle(), &launch);
            let handle = app.handle().clone();

            std::thread::spawn(move || {
                // Dropping `monitor` returns the fans to automatic control. It is a local,
                // so it drops before the captured `stop_token` reports the thread as done.
                let mut monitor = Monitor::new();
                loop {
                    // Apply pending fan commands before sleeping
                    while let Ok(cmd) = fan_rx.try_recv() {
                        monitor.handle_fan_command(cmd);
                    }

                    if stop_token.stopped_within(Duration::from_secs(1)) {
                        break;
                    }

                    let metrics = monitor.collect();
                    if let Err(e) = handle.emit("metrics-update", &metrics) {
                        eprintln!("[HybridGauge] emit error: {e}");
                    }
                }
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            set_fan_speed,
            set_amd_fan_speed,
            set_optimization_mode,
            launch_view,
            close_window
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| match event {
            // ExitRequested comes first and still holds the single-instance lock, so a
            // restarted app cannot set fans that this one then resets. Windows sign-out
            // skips ExitRequested and only sends Exit.
            RunEvent::ExitRequested { .. } | RunEvent::Exit => {
                if !app.state::<MonitorStopper>().stop_and_wait(EXIT_WAIT) {
                    eprintln!("[HybridGauge] Monitor did not stop in time; fans may still be manual");
                }
            }
            _ => {}
        });
}
