# Roadmap

## Done (0.1)

- FLIR radiometric JPEG and FFF: temperatures, visible photo, camera info, measurements, camera palette, GPS,
  picture-in-picture alignment
- Single-band TIFF and 16-bit PNG import and export
- Thermal, Overlay and Visible views; edges from the photo; automatic parallax correction with manual fine-tuning
- Movable and user-added spots; recomputing temperatures with other measurement parameters
- `planck-cli`: inspect, at, render, export, align
- Builds: Linux AppImage (self-updating), Windows zip, macOS app

## Next

- More camera formats: Fluke `.is2`, HTI / ToolTop, InfiRay IRG (reading, and writing where the format allows)
- InfraTec IRB as saved by IRBIS (compressed images); recomputing Testo temperatures with other parameters;
  aligning the Testo photo with the thermal image
- Confirm areas, ellipses and lines, and cropped picture-in-picture insets, with real files (only spots and
  full-frame insets are confirmed; see `docs/formats.md`)
- Move, resize and add boxes and lines, not only spots
- Remember the last palette, unit and window size between sessions
- Translations
- Thumbnails for file managers
