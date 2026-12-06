# planck

Read [`AGENTS.md`](AGENTS.md) first; its rules apply, and its Architecture section is the authoritative layout.
Format knowledge and its provenance: [`docs/formats.md`](docs/formats.md); the radiometry and its sources:
[`docs/radiometry.md`](docs/radiometry.md); plans: [`ROADMAP.md`](ROADMAP.md).

Layout in short (layers depend only on lower ones, and nothing below L2 uses a GUI toolkit or a file dialog;
`cargo xtask layers` checks both):
`crates/thermogram` (L0: reading, radiometry, palettes, measurements, alignment, composition),
`crates/engine` (L1: the `Session`, every action as a command, saved settings),
`crates/ui-egui` (L2: the viewer's screens, themes, icons, headless tests and `ui_shot` screenshots),
`apps/planck` (desktop window), `apps/planck-cli` (command line), `apps/planck-web` (browser page),
`xtask` (`cargo xtask ci`, `layers`, `web-parity`).
