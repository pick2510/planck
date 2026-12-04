//! planck in the browser: the desktop viewer ([`planck_ui_egui::App`]) through eframe's web runner. Build with
//! `trunk build --release` in this folder (the site goes to `dist/web` at the top of the workspace).
//!
//! What differs from the desktop, and why, is listed in AGENTS.md (Desktop and web): files are picked or dropped
//! (Previous and Next go through the files given together), saving is a download, the settings live in the
//! browser's storage, and there is no Quit.

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod web;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn main() {
    web::start();
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn main() {
    eprintln!("planck-web runs in a browser: build it with `trunk build --release` in apps/planck-web");
}
