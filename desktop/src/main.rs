#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod install;
mod log_view;
mod platform;
mod settings_view;
mod single_instance;
mod state;
mod torrents_view;
mod tray;
mod ui;
mod updates;
mod window;

slint::include_modules!();

fn main() {
    app::run();
}
