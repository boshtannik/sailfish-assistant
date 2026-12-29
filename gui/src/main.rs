//! Sailfish Assistant GUI frontend.
//!
//! Thin QML/Silica shell over the Rust assistant core: the bridge owns the
//! core, plugins, Jolla Notes DB, timers backend and selected model.

mod bridge;
mod dev_model;

use std::cell::RefCell;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use qmetaobject::QObjectPinned;
use sailors::sailfishapp::QmlApp;

use bridge::AppBridge;

const MAIN_QML: &str = "qml/harbour-sailfish-assistant.qml";
const APP_NAME: &str = "harbour-sailfish-assistant";

struct Logger {
    file: Option<Mutex<std::fs::File>>,
}

impl log::Log for Logger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format!(
            "[{} {} {}] {}\n",
            record.level(),
            record.target(),
            record.line().unwrap_or(0),
            record.args()
        );
        let _ = std::io::stderr().write_all(line.as_bytes());
        if let Some(file) = &self.file {
            if let Ok(mut file) = file.lock() {
                let _ = file.write_all(line.as_bytes());
            }
        }
    }

    fn flush(&self) {
        let _ = std::io::stderr().flush();
        if let Some(file) = &self.file {
            if let Ok(mut file) = file.lock() {
                let _ = file.flush();
            }
        }
    }
}

fn init_logging() {
    let file = std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|home| home.join(".cache/harbour-sailfish-assistant"))
        .and_then(|dir| {
            std::fs::create_dir_all(&dir).ok()?;
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join("app.log"))
                .ok()
        })
        .map(Mutex::new);
    let logger = Box::new(Logger { file });
    let _ = log::set_boxed_logger(logger);
    log::set_max_level(log::LevelFilter::Info);
    log::info!(
        "--- harbour-sailfish-assistant starting (pid={}) ---",
        std::process::id()
    );
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    init_logging();

    let bridge = RefCell::new(AppBridge::default());
    let bridge_pinned = unsafe { QObjectPinned::new(&bridge) };
    bridge.borrow_mut().init();

    let mut app = QmlApp::application(APP_NAME.to_string());
    app.set_object_property("bridge".into(), bridge_pinned);
    app.set_source(QmlApp::path_to(MAIN_QML.into()));
    app.show_full_screen();
    app.exec();

    log::info!("QML closed, exiting");
    Ok(())
}
