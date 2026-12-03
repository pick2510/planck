# Attribution

Every asset in this repository, with its origin and licence.

| Path | What | Author | Source | Licence | Notes |
|------|------|--------|--------|---------|-------|
| `assets/icon/planck.png`, `assets/icon/planck-256.png` | App icon | planck contributors | original work, drawn in code by `crates/thermogram/examples/icon.rs` (2026-12-03) | MIT OR Apache-2.0 | Regenerate with `cargo run -p planck-thermogram --example icon -- assets/icon` |
| `crates/thermogram/src/palette.rs` (`HotMetal`, `WhiteHot`, `BlackHot`) | Colour palettes | planck contributors | original work | MIT OR Apache-2.0 | Colour stops chosen by us |

Palettes taken from dependencies (not stored in this repository): turbo, inferno, magma, plasma, viridis and
cividis come from the [`colorous`](https://crates.io/crates/colorous) crate (MIT OR Apache-2.0).

No real thermograms are in this repository; tests generate their own files.
