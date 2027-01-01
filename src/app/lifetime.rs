//! Starting up, watching what runs and closing down.

use super::{with_runtime, CommandResult, Runtime};
use kazorbit_core::{Catalog, RunSnapshot, RunState, ServiceHealth};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
#[cfg(target_os = "macos")]
use tauri::Manager;
use tauri::{AppHandle, State};

pub static TERMINATE: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
pub extern "C" fn request_termination(_signal: libc::c_int) {
    TERMINATE.store(true, Ordering::SeqCst);
}

/// Close cleanly, stopping services, when the desktop session or a terminal
/// asks Kazorbit to quit. Windows tells the window itself.
#[cfg(unix)]
pub fn watch_signals() {
    let handler = request_termination as extern "C" fn(libc::c_int) as libc::sighandler_t;
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        // SAFETY: the handler only stores to an atomic.
        unsafe { libc::signal(signal, handler) };
    }
}

#[cfg(not(unix))]
pub fn watch_signals() {}

/// The usual macOS menus, with Quit closing the window so that running services
/// are warned about first. The stock Quit item ends the app outright.
#[cfg(target_os = "macos")]
pub fn mac_menu(app: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem as Item, Submenu};
    app.menu(|app| {
        let quit = MenuItem::with_id(app, "quit", "Quit Kazorbit", true, Some("CmdOrCtrl+Q"))?;
        let application = Submenu::with_items(
            app,
            "Kazorbit",
            true,
            &[
                &Item::about(app, None, None)?,
                &Item::separator(app)?,
                &Item::hide(app, None)?,
                &Item::hide_others(app, None)?,
                &Item::separator(app)?,
                &quit,
            ],
        )?;
        let edit = Submenu::with_items(
            app,
            "Edit",
            true,
            &[
                &Item::undo(app, None)?,
                &Item::redo(app, None)?,
                &Item::separator(app)?,
                &Item::cut(app, None)?,
                &Item::copy(app, None)?,
                &Item::paste(app, None)?,
                &Item::select_all(app, None)?,
            ],
        )?;
        let window = Submenu::with_items(
            app,
            "Window",
            true,
            &[
                &Item::minimize(app, None)?,
                &Item::maximize(app, None)?,
                &Item::close_window(app, None)?,
            ],
        )?;
        Menu::with_items(app, &[&application, &edit, &window])
    })
    .on_menu_event(|app, event| {
        if event.id() == "quit" {
            match app.get_webview_window("main") {
                Some(window) => {
                    let _ = window.close();
                }
                None => app.exit(0),
            }
        }
    })
}

#[cfg(not(target_os = "macos"))]
pub fn mac_menu(app: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    app
}

pub fn save_runs(runtime: &Runtime, snapshots: &[RunSnapshot]) {
    if snapshots.is_empty() {
        return;
    }
    let saved = Catalog::open(&runtime.database)
        .and_then(|mut catalog| catalog.save_run_snapshots(snapshots));
    if let Err(error) = saved {
        eprintln!("kazorbit: could not record running services: {error}");
    }
}

fn without_logs(snapshots: &[RunSnapshot]) -> Vec<RunSnapshot> {
    let mut quiet = snapshots.to_vec();
    for service in quiet.iter_mut().flat_map(|s| &mut s.run.services) {
        service.logs.clear();
    }
    quiet
}

/// Keep the catalog's picture of what is running current, so it survives a
/// restart and read-only integrations can see it.
pub fn monitor(app: AppHandle, runtime: Runtime) {
    let mut last: Vec<RunSnapshot> = Vec::new();
    let mut saved_at = Instant::now();
    let mut exiting = false;
    loop {
        std::thread::sleep(Duration::from_millis(500));
        if TERMINATE.load(Ordering::SeqCst) && !exiting {
            exiting = true;
            app.exit(0);
        }
        let snapshots = runtime.services.snapshots();
        let active = snapshots
            .iter()
            .any(|snapshot| snapshot.run.state.is_active());
        // A change of state is kept at once. Output alone changes constantly.
        let changed = snapshots != last;
        let due = (changed || active) && saved_at.elapsed() >= Duration::from_secs(5);
        if due || (changed && without_logs(&snapshots) != without_logs(&last)) {
            save_runs(&runtime, &snapshots);
            saved_at = Instant::now();
            last = snapshots;
        }
    }
}

/// A run Kazorbit did not see end, so that it is not reported as running.
fn no_longer_tracked(mut snapshot: RunSnapshot) -> RunSnapshot {
    let message = || Some("Kazorbit closed before this ended and no longer tracks it".into());
    snapshot.run.state = RunState::Stopped;
    snapshot.run.message = message();
    for service in &mut snapshot.run.services {
        if service.state.is_active() {
            service.state = RunState::Stopped;
            service.health = ServiceHealth::Stopped;
            service.pid = None;
            service.message = message();
        }
    }
    snapshot.identities.clear();
    snapshot
}

/// Upgrade the catalog once, before commands race to open it, and take back the
/// services a previous session left running.
pub fn restore_session(runtime: &Runtime) {
    let loaded = runtime
        .catalog()
        .and_then(|catalog| Ok((catalog.settings()?, catalog.load_run_snapshots()?)));
    match loaded {
        Ok((settings, snapshots)) => {
            runtime
                .services
                .set_stop_background_on_exit(settings.stop_background_on_exit);
            let booted = kazorbit_core::boot_time().unwrap_or(0);
            let mut ended = Vec::new();
            for (mut snapshot, updated) in snapshots {
                // Containers Kazorbit left running do not outlive a restart of
                // the computer.
                if updated < booted {
                    snapshot
                        .specs
                        .iter_mut()
                        .for_each(|spec| spec.background = false);
                }
                if !runtime.services.recover(&snapshot) && snapshot.run.state.is_active() {
                    ended.push(no_longer_tracked(snapshot));
                }
            }
            save_runs(runtime, &ended);
        }
        Err(error) => eprintln!("kazorbit: could not open the catalog: {}", error.message),
    }
}

/// Stop what stops with the app. Safe to run twice.
pub fn close_down(runtime: &Runtime) {
    runtime.archives.cancel_all();
    runtime.services.shutdown();
    runtime.tasks.shutdown();
    save_runs(runtime, &runtime.services.snapshots());
}

/// Stopping can take as long as a stop command does, so the window asks for it
/// while it is still there to say so, and is closed when it is done.
#[tauri::command]
pub async fn quit(app: AppHandle, state: State<'_, Runtime>) -> CommandResult<()> {
    with_runtime(state, |runtime| {
        close_down(&runtime);
        Ok(())
    })
    .await?;
    app.exit(0);
    Ok(())
}
