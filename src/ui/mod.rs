#![allow(dead_code)]
pub mod about;
pub mod bootstrapper;
pub mod controls;
pub mod dialogs;
pub mod element;
pub mod geometry;
pub mod gfx;
pub mod image;
pub mod installer;
pub mod loading;
pub mod platform;
pub mod settings;
#[cfg(test)]
mod shots;
pub mod text;
pub mod theme;
pub mod theme_editor;
pub mod tray;
pub mod window;

pub use platform::{invoke, run, run_async};
