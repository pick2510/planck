# Attribution

Every asset in this repository, with its origin and licence.

| Path | What | Author | Source | Licence | Notes |
|------|------|--------|--------|---------|-------|
| `assets/icon/planck.png`, `assets/icon/planck-256.png` | App icon | planck contributors | original work, drawn in code by `crates/thermogram/examples/icon.rs` (2026-12-03) | MIT OR Apache-2.0 | Regenerate with `cargo run -p planck-thermogram --example icon -- assets/icon` |
| `assets/social/planck-social.png` | Preview picture for link previews (web page, repository) | planck contributors | original work: a screenshot of planck made by `assets/social/social.jsonl` (ui_shot) of a made-up scene written by `assets/social/scene.py` (2026-12-04); no real thermogram | MIT OR Apache-2.0 | Regenerate with the steps in `assets/social/scene.py` |
| `crates/thermogram/src/palette.rs` (`HotMetal`, `Rainbow`, `WhiteHot`, `BlackHot`) | Colour palettes | planck contributors | original work | MIT OR Apache-2.0 | Colour stops chosen by us |
| `docs/images/main.png`, `docs/images/overlay.png`, `docs/images/building.png`, `docs/images/report.png`, `docs/images/profile.png` | README pictures | planck contributors | original work: screenshots of planck made by the `ui_shot` scripts in `crates/ui-egui/examples/shots/readme/` (2026-12-11) of the published sample files in `testfiles/` | MIT OR Apache-2.0; the pictured sample files are MIT (see `testfiles/` below) | Regenerate with the steps in the first line of `crates/ui-egui/examples/shots/readme/main.jsonl` |
| `crates/ui-egui/examples/shots/emissivity-walls.png` | Made-up emissivity image for the `emissivity-*.jsonl` screenshot scripts | planck contributors | original work (2026-12-08): an 80 × 60 8-bit grayscale PNG, 153 (ε 0.600) over the lower half, 230 (ε 0.902) over the upper right, 0 (the image's) elsewhere; no measured data | MIT OR Apache-2.0 | Regenerate with any image tool from that description |
| `testfiles/` (the 12 files listed by name in `.gitignore`) | Sample thermograms: Testo 883 with IRSoft-saved copies, InfraTec VarioScan HR (camera and IRBIS-saved, with bitmap exports), FLIR C2 | planck maintainer | provided and published by the maintainer (2026-12-03) | MIT ([`LICENSE-MIT`](LICENSE-MIT)), granted by the maintainer | For checks by hand; the automated tests generate their own files. The FLIR and Testo files hold camera serial numbers; none hold GPS positions |

Design inspiration (ideas only; no code, artwork or icons were copied):

- The ribbon's layout (header, tab strip, captioned groups of big and small buttons) follows the idea of
  [RustGIS](https://github.com/pick2510/RustGIS)'s ribbon (Apache-2.0); planck's tabs, look and code are its own.
- The icons (`crates/ui-egui/src/icons.rs`, drawn in code by planck contributors, MIT OR Apache-2.0) follow the
  approach of SolidCraft's icon specification as it stood while SolidCraft was MIT OR Apache-2.0 (commit
  `a347568301`): one object with an accent-coloured action cue, warm neutral faces, an ink outline.

Fonts taken from dependencies (not stored in this repository): the report page (`crates/engine/src/report`) draws
its text with Ubuntu Light (Ubuntu Font Licence 1.0) and, for characters it lacks, Hack (MIT, with parts under the
Bitstream Vera licence), both from the [`epaint_default_fonts`](https://crates.io/crates/epaint_default_fonts)
crate, as egui does. A report saved as PDF embeds subsets of them (the glyphs it uses), as both licences allow.

Palettes taken from dependencies (not stored in this repository): turbo, inferno, magma, plasma, viridis and
cividis come from the [`colorous`](https://crates.io/crates/colorous) crate (MIT OR Apache-2.0).
