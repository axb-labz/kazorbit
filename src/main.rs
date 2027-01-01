//! The desktop shell: every command the window can call, plus the lifetime of
//! the services Kazorbit supervises.

// No console window behind the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;

use app::lifetime::{close_down, mac_menu, monitor, restore_session, watch_signals};
use app::Runtime;
use kazorbit_core::{ArchiveOperationRegistry, ServiceManager, TaskManager};
use std::fs::{File, TryLockError};
use std::path::Path;
use std::sync::Arc;
use tauri::{Manager, RunEvent};

/// Held for as long as the app runs. `None` if another copy holds it.
fn lock_library(database: &Path) -> std::io::Result<Option<File>> {
    let folder = database.with_file_name("");
    std::fs::create_dir_all(&folder)?;
    let file = File::options()
        .create(true)
        .append(true)
        .open(folder.join("lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        // A filesystem without locks: carry on rather than never start.
        Err(TryLockError::Error(_)) => Ok(Some(file)),
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some("mcp") {
        if let Err(error) = kazorbit_core::mcp::run(args) {
            eprintln!("kazorbit-mcp: {error}");
            std::process::exit(2);
        }
        return;
    }
    watch_signals();
    // First, so a second launch ends before it touches the library. Two windows
    // could otherwise clean or delete under each other's running work.
    let mut builder = tauri::Builder::default();
    // Not in a development build: one pointed at its own library would only wake
    // the installed app. The lock on the library still holds for both.
    if !cfg!(debug_assertions) {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }));
    }
    let app = mac_menu(builder)
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let runtime = Runtime {
                services: Arc::new(ServiceManager::default()),
                tasks: TaskManager::default(),
                archives: ArchiveOperationRegistry::default(),
                database: app.path().app_data_dir()?.join("catalog.sqlite"),
            };
            // The plugin above needs a session bus on Linux; this does not.
            let Some(lock) = lock_library(&runtime.database)? else {
                eprintln!("kazorbit: already running with this library");
                std::process::exit(0);
            };
            app.manage(lock);
            restore_session(&runtime);
            app.manage(runtime.clone());
            let handle = app.handle().clone();
            std::thread::spawn(move || monitor(handle, runtime));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app::projects::list_projects,
            app::projects::add_folder,
            app::projects::scan_root,
            app::projects::cancel_scan,
            app::projects::get_project,
            app::projects::refresh_project,
            app::projects::mark_opened,
            app::projects::set_lifecycle,
            app::projects::update_metadata,
            app::projects::remove_project,
            app::projects::correct_stack,
            app::projects::add_component,
            app::projects::merge_component,
            app::projects::list_collections,
            app::projects::create_collection,
            app::projects::rename_collection,
            app::projects::delete_collection,
            app::projects::add_project_to_collection,
            app::projects::remove_project_from_collection,
            app::running::list_service_profiles,
            app::running::save_service_profile,
            app::running::delete_service_profile,
            app::running::detect_setups,
            app::running::export_setup_file,
            app::projects::move_project,
            app::projects::move_component,
            app::health::failure_report,
            app::health::handover_report,
            app::health::attention,
            app::health::port_clashes,
            app::running::launch_service_profile,
            app::running::restart_service_profile,
            app::running::stop_service_profile,
            app::running::cancel_service_start,
            app::running::stop_run_service,
            app::running::restart_run_service,
            app::running::release_service,
            app::running::list_scripts,
            app::running::run_script,
            app::running::stop_script,
            app::running::list_runs,
            app::health::project_doctor,
            app::health::release_readiness,
            app::health::release_diff_preview,
            app::health::save_text_file,
            app::health::cleanup_preview,
            app::health::execute_cleanup,
            app::health::list_quarantine,
            app::health::restore_quarantined,
            app::health::purge_quarantine,
            app::backup::create_project_archive,
            app::backup::verify_project_archive,
            app::backup::restore_project_archive,
            app::backup::cancel_archive_operation,
            app::backup::find_interrupted_archives,
            app::backup::archive_progress,
            app::backup::discard_interrupted_archive,
            app::settings::open_project_action,
            app::settings::open_url,
            app::settings::get_settings,
            app::settings::save_settings,
            app::settings::get_mcp_config,
            app::settings::get_agents,
            app::settings::save_agent_access,
            app::settings::set_agent_projects,
            app::settings::clear_agent_activity,
            app::toolkit::task_plan,
            app::toolkit::start_task,
            app::toolkit::list_tasks,
            app::toolkit::cancel_task,
            app::toolkit::list_generators,
            app::toolkit::start_create,
            app::toolkit::adopt_project,
            app::toolkit::system_info,
            app::toolkit::ports,
            app::toolkit::stop_listener,
            app::toolkit::git_overview,
            app::toolkit::environment,
            app::toolkit::fix_environment,
            app::health::add_starting_file,
            app::toolkit::templates,
            app::toolkit::keep_template,
            app::toolkit::remove_template,
            app::toolkit::use_template,
            app::inspect::security_scan,
            app::inspect::runtime_checks,
            app::inspect::service_diagnostics,
            app::inspect::export_plan,
            app::inspect::export_project,
            app::lifetime::quit
        ])
        .build(tauri::generate_context!())
        .expect("error while building Kazorbit");
    app.run(|app, event| {
        if let RunEvent::Exit = event {
            close_down(&app.state::<Runtime>());
        }
    });
}
