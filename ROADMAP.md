# Roadmap

## Done (0.1)

- FLIR radiometric JPEG and FFF: temperatures, visible photo, camera info, measurements, camera palette, GPS,
  picture-in-picture alignment
- testo BMT (temperatures, visible photo, measurements, palette) and InfraTec IRB from VarioSCAN cameras
- Single-band TIFF and 16-bit PNG import and export
- Thermal, Overlay and Visible views; edges from the photo; automatic parallax correction with manual fine-tuning
- Measurements: spots, boxes, lines and polylines, added, moved, resized and renamed; recomputing temperatures with
  other measurement parameters (FLIR and InfraTec files)
- Profiles: the temperature along a line or polyline, plotted, saved as CSV or PNG
- Ribbon with planck's own icons, an inspector pane, light and dark theme; the last palette, unit, theme and pane
  choices kept for the next start
- In the browser: the same viewer as a web page (GitHub Pages), files read locally and saved as downloads
- `planck-cli`: inspect, at, render, export, align, profile, and every viewer action by id (`run`, `commands`)
- Builds: Linux AppImage (self-updating), Windows zip, macOS app, web app

## Next

- Layout manager for exported images: arrange the thermal image, the photo, the colour bar, the measurements' table,
  profiles and notes on a page, and export it as one picture (a report page)
- Copy and paste measurement parameters (emissivity, distance, reflected and air temperature, humidity, window
  transmission) from one thermogram to a series of others, e.g. all the files of a folder or those picked together
- A strip of thumbnails above the status bar for browsing the thermograms of the opened folder: the current one
  marked, click one to open it, scroll through long folders
- More camera formats: Fluke `.is2`, HTI / ToolTop, InfiRay IRG (reading, and writing where the format allows)
- InfraTec IRB as saved by IRBIS (compressed images); recomputing testo temperatures with other parameters;
  aligning the testo photo with the thermal image
- Confirm areas, ellipses and lines, and cropped picture-in-picture insets, with real files (only spots and
  full-frame insets are confirmed; see `docs/formats.md`)
- Remember the window size between sessions
- Translations
- Thumbnails for file managers
