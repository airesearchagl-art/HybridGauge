mod lhm_bridge;
mod monitor;
mod settings;
mod shutdown;
use monitor::{FanCommand, Monitor};
use shutdown::MonitorStopper;

use std::sync::mpsc::{self, Sender};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};

pub struct FanControl(pub Sender<FanCommand>);

/// How long exit may wait for the fans to go back to automatic control. The first WMI
/// query after start can take several seconds; normally the wait ends much sooner.
const EXIT_WAIT: Duration = Duration::from_secs(15);

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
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

    tauri::Builder::default()
        // Must stay first: a second instance exits here, before it can touch the fans.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main_window(app)))
        .plugin(tauri_plugin_opener::init())
        .manage(FanControl(fan_tx))
        .manage(stopper)
        .setup(|app| {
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
        .invoke_handler(tauri::generate_handler![set_fan_speed, set_amd_fan_speed, set_optimization_mode])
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
