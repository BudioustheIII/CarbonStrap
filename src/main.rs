#![cfg_attr(not(test), windows_subsystem = "windows")]

mod activity;
mod api;
mod app;
mod app_data;
mod assets;
mod bootstrapper;
mod builds;
mod deployment;
mod discord;
mod enums;
mod error;
mod fastflags;
mod frontend;
mod http;
mod i18n;
mod installer;
mod json;
mod launch_handler;
mod launch_settings;
mod logger;
mod manifest;
mod paths;
mod roblox_api;
mod settings;
mod tasks;
mod ui;
mod util;
mod watcher;

fn main() {
    ui::run(|| app::on_startup(std::env::args().skip(1).collect()));
    app::end_process(0);
}
