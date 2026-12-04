# Changelog

## 0.1.0 (unreleased)

First version: see [README.md](README.md) for the feature list.

- The viewer and `planck-cli` run the same engine (`crates/engine`): every action is a command with an id.
  `planck-cli commands` lists them and `planck-cli run FILE --cmd ID[=JSON]` runs them, including the measurement
  window transmission and removing measurements, which the command line could not change before.
- The viewer has a light and a dark theme. It follows the system's, dark where the system reports none; the choice
  in the window (top right) is kept for the next start, and `planck --theme light|dark|system` picks one for a run.
- The viewer lives in its own crate (`crates/ui-egui`). Headless tests drive it through its accessibility tree,
  and `ui_shot` (an example in that crate) saves screenshots from a script without a window or display.
- `cargo xtask layers` checks the crate layering; `cargo xtask ci` runs every check before a commit.
