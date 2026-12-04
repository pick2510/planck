# Changelog

## 0.1.0 (unreleased)

First version: see [README.md](README.md) for the feature list.

- The viewer and `planck-cli` run the same engine (`crates/engine`): every action is a command with an id.
  `planck-cli commands` lists them and `planck-cli run FILE --cmd ID[=JSON]` runs them, including the measurement
  window transmission and removing measurements, which the command line could not change before.
- `cargo xtask layers` checks the crate layering; `cargo xtask ci` runs every check before a commit.
