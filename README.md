# planck – thermogram viewer

<img src="assets/icon/planck-256.png" width="80" align="right" alt="planck icon">

A viewer for thermograms (thermal images) from FLIR, testo and InfraTec cameras, for quantitative thermography and
building diagnostics. It recomputes temperatures from the camera's raw values when you change emissivity and the
other measurement parameters (for the formats that store raw values), measures them, and saves the analysis beside the file, which it never modifies.
Written in Rust with [egui](https://github.com/emilk/egui); the same viewer runs on Linux, Windows, macOS and in the
browser.

**[Open it in the browser](https://pick2510.github.io/planck/)** (files are read there, never uploaded) ·
**[Downloads](https://github.com/pick2510/planck/releases)** · [Using the viewer](docs/viewer.md) ·
[Command line](docs/cli.md) · [Roadmap](ROADMAP.md) · [Changelog](CHANGELOG.md) ·
[Contributing](AGENTS.md)

![planck with a testo BMT thermogram: the tool pane, the camera's measurements and an added spot, the inspector and
the folder strip](docs/images/main.png)

## What it does

- **Temperatures** under the pointer in °C, °F or K; palettes (the camera's own and others), discrete colours,
  isotherms, transparency, and a range fitted to the image or the climate, or dragged on the colour bar.
- **Radiometry:** emissivity, reflected and air temperature, distance, humidity and IR window applied to the raw
  values per image; emissivity, reflected temperature and distance also per measurement or mask region, and
  emissivity per pixel. Every equation documented with its source ([radiometry](docs/radiometry.md)), and the
  uncertainty you assume propagated to every reading.
- **Measurements:** spots, boxes, ellipses, polygons, lines and polylines from the tool pane, a magic wand, hot and
  cold spots; statistics, histograms, profiles, differences, formulas, alarms, and length or area on the object
  ([measurements](docs/measurements.md)).
- **Building diagnostics:** dew point, surface humidity, fRsi and the surfaces at risk of mould or condensation, from
  a climate given by hand or a data logger's CSV at each capture time ([building physics](docs/building.md)).
- **Photo:** the camera's visible photo, with the thermal image inset, the parallax between both cameras checked
  automatically, and the photo's edges blended in.
- **Reports:** a page laid out on the Report tab from the image, photo, tables, plots, parameters and notes, saved
  as PDF, PNG or JPEG ([report](docs/report.md)).
- **Comparison:** two thermograms side by side in one colour scale, zoomed and moved together, the temperature
  under the pointer read on both; registered on their content, their difference pixel by pixel shown and saved, the
  measurements read on both with their change, and a before and after pair kept with the analysis
  ([comparing](docs/compare.md)).
- **Saved analyses and projects:** measurements, parameters and colour scale kept in a sidecar beside the thermogram,
  or several thermograms' in one project ([analysis](docs/analysis.md)).
- **Panoramas:** frames shot from one standpoint joined into one image of temperatures, each pixel as the nearest
  frame measured it, with any camera ([panoramas](docs/stitching.md)).
- **Export:** the view as an image, the temperatures as TIFF, 16-bit PNG or CSV, statistics as CSV or JSON, maps of
  uncertainty, surface humidity and fRsi.
- **Scripts and agents:** `planck-cli` runs every viewer action ([command line](docs/cli.md)); `planck-cli mcp` serves
  planck to AI agents over the Model Context Protocol ([MCP](docs/mcp.md)).

## In pictures

| | |
|:---:|:---:|
| ![Overlay: the photo with the thermal image inset](docs/images/overlay.png) | ![Building diagnostics: the climate, fRsi and the surfaces at risk in cyan](docs/images/building.png) |
| Overlay: photo and thermal image, parallax checked, edges blended in | Building diagnostics: dew point, fRsi, the surfaces at risk |
| ![The Report tab: a page with the image, photo, tables, profile and histogram](docs/images/report.png) | ![A polyline's temperature profile](docs/images/profile.png) |
| The Report tab, saved as PDF, PNG or JPEG | A temperature profile along a polyline |

## File formats

| Format                                   | Temperatures | Recomputed | Photo | Measurements | Palette | GPS | Write |
|------------------------------------------|:------------:|:----------:|:-----:|:------------:|:-------:|:---:|:-----:|
| Radiometric JPEG from FLIR cameras, FFF  | ✓            | ✓          | ✓     | ✓            | ✓       | ✓   |       |
| Testo BMT (testo 865 … 883)              | ✓            |            | ✓     | ✓            | ✓       |     |       |
| Testo BMT, older layout (testo 881)      | ✓            |            | ✓     |              |         |     |       |
| InfraTec IRB from VarioSCAN cameras      | ✓            | ✓          |       |              |         |     |       |
| Single-band TIFF (°C as float, or cK)    | ✓            |            |       |              |         |     | ✓     |
| 16-bit grayscale PNG (centikelvin)       | ✓            |            |       |              |         |     | ✓     |
| CSV text, °C (export; `compare` reads it)|              |            |       |              |         |     | ✓     |

*Recomputed:* temperatures worked out again from the raw values with other measurement parameters. BMT files store
the camera's finished temperatures.

*Photo* for BMT: the files store no photo alignment; for the testo 883 planck uses one it fitted, so its files get
the overlay and edges too (when the photo can be read and is 4:3 and the lens's field of view is recorded and between
1° and 120°, as the camera writes them). Likewise for the testo 881 (when the photo can be read and is 4:3; fitted
with one lens, as the files don't name theirs).

Tested with a FLIR Edge Pro, a testo 883, an InfraTec VarioSCAN hr and the testo 881-3 files of a public dataset;
IRB files compressed by IRBIS can't be read yet. Other cameras writing these formats should work: please report files
that don't. Details: [formats](docs/formats.md), [validation](docs/validation.md).

## Install

Download a build from [Releases](https://github.com/pick2510/planck/releases): an AppImage for Linux (it can update
itself with AppImageUpdate), a zip for Windows, a disk image for macOS (Apple Silicon and Intel; signed with a
Developer ID and notarized by Apple, so it opens without a warning: drag planck into Applications), and a zip of the web app to host yourself. Or build it:

```sh
cargo run --release -p planck -- path/to/thermogram.jpg
```

The web app: `rustup target add wasm32-unknown-unknown`, then `trunk build --release` in `apps/planck-web`.

## Command line

```sh
planck-cli inspect IR_0001.jpg                    # format, temperatures, camera, measurements (--json)
planck-cli render IR_0001.jpg -o view.jpg --mode overlay --palette turbo
planck-cli export IR_0001.jpg -o temps.tiff       # the temperatures as 32-bit float °C
planck-cli run IR_0001.jpg --cmd measure.add='{"items":[{"shape":"40,30"}]}' --cmd analysis.save
planck-cli stitch SR*.BMT -o panorama.tif         # a burst joined into one panorama of temperatures
```

More in [docs/cli.md](docs/cli.md).

## Acknowledgements

planck took the feature set of [Blackbody](https://github.com/anieuwland/blackbody) by Arthur Nieuwland, a GTK
thermogram viewer, as its starting point, and has since developed in its own direction. planck is an independent
implementation: no Blackbody code was used, and planck does not share Blackbody's licence (EUPL-1.2). The headless
screenshots, the web page's loading logo and the MCP server's sans-I/O design follow
[RustGIS](https://github.com/opengeos/RustGIS) (Apache-2.0); no RustGIS code was used.

FLIR is a trademark of Teledyne FLIR LLC. planck is not affiliated with or endorsed by Teledyne FLIR; the name is
used only to say which files planck opens. planck is named after Planck's law, and is not affiliated with any
company, product or organisation named Planck.

## Licence

MIT OR Apache-2.0, at your option ([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE)).
