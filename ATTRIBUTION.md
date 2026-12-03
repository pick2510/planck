# Attribution

Every asset in this repository, with its origin and licence.

| Path | What | Author | Source | Licence | Notes |
|------|------|--------|--------|---------|-------|
| `assets/icon/planck.png`, `assets/icon/planck-256.png` | App icon | planck contributors | original work, drawn in code by `crates/thermogram/examples/icon.rs` (2026-12-03) | MIT OR Apache-2.0 | Regenerate with `cargo run -p planck-thermogram --example icon -- assets/icon` |
| `crates/thermogram/src/palette.rs` (`HotMetal`, `WhiteHot`, `BlackHot`) | Colour palettes | planck contributors | original work | MIT OR Apache-2.0 | Colour stops chosen by us |
| `testfiles/*` (the 12 files listed by name in `.gitignore`) | Sample thermograms: Testo 883 with IRSoft-saved copies, InfraTec VarioScan HR (camera and IRBIS-saved, with bitmap exports), FLIR C2 | planck maintainer | published by the maintainer (2026-12-03) | MIT ([`LICENSE-MIT`](LICENSE-MIT)) | For checks by hand; the automated tests generate their own files. They hold camera serial numbers, no GPS positions |

Palettes taken from dependencies (not stored in this repository): turbo, inferno, magma, plasma, viridis and
cividis come from the [`colorous`](https://crates.io/crates/colorous) crate (MIT OR Apache-2.0).
