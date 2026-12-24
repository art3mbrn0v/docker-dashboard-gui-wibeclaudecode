use adw::gtk::glib;
use adw::prelude::*;
use docker_service_gui::schedule::run_task;
use docker_service_gui::watch::notify;
use docker_service_gui::{APP_ID, window};

/// If the system does not tell where this program is, its name has to do.
const APP_NAME: &str = "docker-service-gui";
const SIGHUP: i32 = 1;
const SIGTERM: i32 = 15;

fn main() -> glib::ExitCode {
    let arguments: Vec<String> = std::env::args().collect();
    // How the timers of the schedule start this program: no window, only the work.
    if let [_, option, id] = &arguments[..]
        && option == "--run-task"
    {
        let config_dir = glib::user_config_dir();
        let is_done = glib::MainContext::default().block_on(run_task(&config_dir, id));
        return if is_done {
            glib::ExitCode::SUCCESS
        } else {
            glib::ExitCode::FAILURE
        };
    }
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(|app| {
        // A second launch only brings the existing window to the front.
        match app.active_window() {
            Some(existing) => existing.present(),
            None => {
                let program = std::env::current_exe().unwrap_or_else(|_| APP_NAME.into());
                let config_dir = glib::user_config_dir();
                window::build(app, &config_dir, &program, notify::desktop).present();
            }
        }
    });
    // Also ends the commands that the window runs, like `docker events`.
    for signal in [SIGHUP, SIGTERM] {
        let app = app.downgrade();
        glib_unix::unix_signal_add_local(signal, move || {
            if let Some(app) = app.upgrade() {
                for window in app.windows() {
                    let _ = WidgetExt::activate_action(&window, "win.quit-now", None);
                }
            }
            glib::ControlFlow::Continue
        });
    }
    app.run()
}
