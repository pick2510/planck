//! planck L3: the viewer's egui interface. It shows a [`planck_engine::Session`] and runs its commands by id; the
//! theme ([`theme`]) and the window's own commands (`ui.*`) live here. Nothing below this layer knows egui.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable, clippy::indexing_slicing)]

mod app;
pub mod cursors;
/// Public for the integration tests.
pub mod hit;
pub mod icons;
pub mod theme;
mod widgets;

pub use app::{App, Download, SettingsStore, Start, UI_COMMANDS, UiCommand};
