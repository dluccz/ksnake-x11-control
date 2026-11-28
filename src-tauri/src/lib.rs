pub mod app_icon;
pub mod app_ui;
pub mod autostart;
pub mod backup;
pub mod battery_alert;
pub mod hid_manager;
pub mod i18n;
pub mod idle;
pub mod key_catalog;
pub mod protocol;
pub mod smart_sync;
pub mod win_window;

pub fn run() {
    app_ui::run();
}
