# planck

Read [`AGENTS.md`](AGENTS.md) first; its rules apply, and its Architecture section is the authoritative layout.
Format knowledge and its provenance: [`docs/formats.md`](docs/formats.md); the radiometry and its sources:
[`docs/radiometry.md`](docs/radiometry.md); plans: [`ROADMAP.md`](ROADMAP.md).

Layout in short (layers depend only on lower ones, and nothing below L3 uses a GUI toolkit or a file dialog;
`cargo xtask layers` checks both):
`crates/thermogram` (L0: reading, radiometry, palettes, measurements, alignment, composition),
`crates/engine` (L1: the `Session`, the engine commands that `planck-cli run --cmd` reaches, saved settings),
`crates/mcp` (L2: the MCP server for AI agents, served by `planck-cli mcp`),
`crates/ui-egui` (L3: the viewer's screens, the window's own `ui.*` commands, themes, icons, headless tests and
`ui_shot` screenshots),
`apps/planck` (desktop window), `apps/planck-cli` (command line), `apps/planck-web` (browser page),
`xtask` (`cargo xtask ci`, `layers`, `web-parity`, `changelog`).
