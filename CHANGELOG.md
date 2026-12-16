# Changelog

## Unreleased

## 0.5.0 (2026-12-16)

Two thermograms compared on a Compare tab in one colour scale: one registered onto the other, the difference mapped,
and the shown file's measurements read on both with their change, the pair kept with the analysis. Radiometric
panoramas stitched from frames shot from one standpoint, with any camera: lens distortion corrected, the field of
view refined from a full circle, the seams shown, and a window to stitch them from the viewer. The inside and
outside climate taken from a data logger's CSV. testo 881 files read, and the photo overlaid on testo 883 and 881
files. The report opened from the View tab. On macOS, a signed and notarized universal disk image.

- macOS: releases come as a disk image (`planck-<version>-macos-universal.dmg`) whose app is signed with a Developer ID, notarized by Apple and stapled, so it opens without the "unidentified developer" warning, offline too. Builds that are not releases (pull requests, pushes to main) still make an unsigned zip; a run started by hand signs as a release does.
- macOS: the app is universal, so it runs on Intel Macs as well as Apple Silicon ones. It is built on an Intel machine, since GitHub often has no Apple Silicon machine free.
- Changes a default: a release's macOS download is a signed universal disk image (`-macos-universal.dmg`) in place of the unsigned Apple Silicon zip (`-macos-arm64.zip`).
- Before and after comparison (`docs/compare.md`):
  - While a file is compared, each of the file shown's measurements is laid onto it through the registration and read there, with its change. The Compare tab labels it, the measurements export adds `compared_…` and `change_…` columns in CSV and a `compared` reading in JSON, and MCP's `inspect` gives it under `compared.shown_measurements`.
  - **Keep with the analysis** (Compare… menu, `compare.keep`) saves the pair in the file shown's analysis, with its registration and whether the difference shows. Opening the file compares it again (new analysis key `compare`; MCP `inspect` gives `kept_comparison`).
  - A kept file that is gone, or that holds another image, is not compared, and the status says so. The command line warns of it on stderr. **Forget the pair kept** (Compare… menu) forgets a pair that isn't the one open.
  - A file whose name isn't text can be compared but not kept.
- Changes a default: while a file is compared, the Compare tab's right half draws the file shown's measurements, read there with their change, in place of the file compared's own. The measurements export gains the comparison's columns and fields. An analysis that keeps a pair is refused by older versions of planck, which don't know its `compare` key.
- Registration and difference maps on the Compare tab (`docs/compare.md`): Register (`compare.register`) finds the
  shift, turn and scale that lay the file compared over the file shown, on the direction of their edges; Adjust…
  (`compare.registration`) gives or clears one by hand. Registered, the file compared is drawn turned onto the file
  shown and places match by content. Difference (`compare.difference`) shows the file compared less the file shown
  at each pixel, blue to red about no change, with its median and 90 % range; Export › Difference map… (`export.difference`)
  writes it as a marked 32-bit float TIFF in kelvin or as CSV. MCP's `inspect` reports both under `compared`. New
  library module `planck_thermogram::register`; `plain::Map::Difference`.
- Changes a default: while a file is compared, the View tab's Compare group has Register, Adjust… and Difference, and
  the Export tab a Difference map group; a TIFF
  marked as planck's temperature difference map is refused as temperatures, as the other maps are.
- A Compare tab shows the file shown beside another thermogram: View › Compare… (the folder's other files, or any
  file) or a thumbnail's menu (Compare with the shown file); commands `compare.open` (a path, or the folder's index)
  and `compare.close`, `ui.compare`. Both share one colour scale, zoom and move together, and the pointer over one is
  marked on the other with both temperatures. The file compared opens with its own sidecar and stays read only
  (`docs/compare.md`).
- Changes a default: while a file is compared, the range that follows the image covers both files (also on the
  thermal image's tab and in its exports); the View tab has a Compare group; a thumbnail's right-click opens a menu.
- The report is opened from the View tab (View › Report), no longer from Export; the mouse wheel over the report zooms
  the page about the pointer (up to eight times fitting the tab), a drag beside it or with the middle button moves it,
  and Fit, Zoom in, Zoom out and 1:1 zoom the page while its tab shows.
- Changes a default: the Report button moved from the Export tab to the View tab (labelled Report); while the report's
  tab shows, the wheel over it zooms the page (it did nothing before), a drag beside the page or with the middle button
  moves it, and Fit, Zoom in, Zoom out and 1:1 (and their keys F, +, −, 1) act on the page instead of the hidden
  picture; the status bar's zoom is the page's then; the report commands' place is View › Report.
- Stitching corrects lens distortion, given (`planck-cli stitch --distortion`, `stitch.run`'s `distortion`) or
  estimated from the frames' overlaps (`--estimate-distortion`, `estimateDistortion`, the panorama window's Lens:
  Correct its distortion), and reports it (`distortion`, `distortion_fit`).
- Changes a default: none for existing calls (no distortion unless given or estimated); the stitching report has
  `distortion` (0 unless corrected) and `distortion_fit` (null unless estimated), and `stitch::Options` has
  `distortion` and `estimate_distortion`.
- Stitching refines the field of view from a full circle when asked (`planck-cli stitch --refine-fov`, the command
  `stitch.run`'s `refineFov`, the panorama window's Refine it from a full circle): starting from the one given or the
  files', it finds the one at which the frames' turns round the circle add up to 360°, and reports it
  (`fov_refined`). For files that don't record their field of view, an estimate given is enough.
- Changes a default: the stitching report has `fov_refined` (null unless refined), and `stitch::Options` has
  `refine_fov` (false by default).
- A panorama shows its seams: its TIFF keeps which frame measured each pixel (a second page), the Image card's Seams
  (`ui.seams`) draws where the frames meet, and the reading under the pointer names the pixel's frame; over MCP,
  `inspect` lists the frames (`panorama_frames`) and `temperature_at` names a pixel's (`panorama_frame`).
- Changes a default: a panorama's TIFF has a second page (one byte a pixel; programs reading one page still get the
  temperatures alone); panoramas saved before have none, and open without seams.
- The panorama window shows a small picture of each file, and This burst ticks the open file and the files beside it
  each shot within 90 s of the one before: by the capture times the files record, else (on the desktop) by when the
  files were written, never one kind of time against the other; at most 64 frames. The engine's thumbnails
  (`Thumb::Ready`) tell when their file was shot (`shot`).
- Changes a default: `App::strip_loading` is also true while the panorama window waits for thumbnails, so what waits
  for it (`ui_shot`'s settle) waits for the window's pictures too.
- The viewer stitches panoramas: Export › Panorama… (also in the File menu) opens a window picking the frames among
  the open file's folder (in the browser, the files given together), with the field of view where their files don't
  record it and the least overlap. Stitch… saves the panorama where the system's dialog says and stitches it in the
  background, with Stop, and the window shows what stitching found (size, span, frames placed and left out, notes).
  In the browser it is stitched at once, downloaded as `FIRST-panorama.tif` and added to the files given, where it
  opens.
- Changes a default: the commands `stitch.run` and `stitch.stop` say they are found at Export › Panorama, not
  `planck-cli › stitch`; the window's own command is `ui.stitch`.
- Changes a default: a stitching begun clears what the one before said (`Session::stitch_news`), so a stitching
  stopped no longer shows an earlier one's error; `Session::stitches_begun` counts the stitchings begun.
- Stitch… never writes the panorama over a file the save dialog didn't ask about: a name given without an
  extension gets `.tif`, and is refused when a file of that name exists already.
- planck stitches panoramas: frames shot from one standpoint, with any camera, joined into one image whose pixels
  are still temperatures, each as the frame whose centre is nearest measured it (`planck-cli stitch`, the command
  `stitch.run`, `docs/stitching.md`). It needs the frames' field of view (from the file, or given) and an overlap
  between them. How much overlapping frames disagree is reported, and frames it cannot join are left out and named.
  The panorama is saved as a TIFF of temperatures that records its frames, which planck opens as a thermogram
  (without a field of view, so no sizes are measured on it; its temperatures exported as a TIFF keep the record).
- planck reads the older Testo BMT layout that the testo 881 writes: a BMP preview followed by tagged records,
  with the temperatures as 32-bit floats in °C and a 640 × 480 photo. Pixels the camera marks as outside its
  measuring range have no temperature, and a note says how many there are. The files store no photo alignment, so
  planck places the thermal image as fitted on testo 881 files with one lens (the photo 1.03 times as wide; the files
  don't name their lens) for the Overlay view and the photo's edges, and checks it for parallax as for FLIR files; a
  note says so. The camera's emissivity and reflected temperature aren't read. Folder browsing offers these files
  when they are named `.bmt`.
- An analysis is no longer saved over a file that starts as a BMP does (as an older BMT does), like over other
  thermograms and images; nor is an export written over an older BMT, under any name.
  Changes a default: an analysis is refused over any file that starts as a BMP does, whatever its name and
  whatever `replace` says; before, an ordinary BMP there was replaced.
- testo 883 files get the Overlay view and the photo's edges (those whose photo can be read and is 4:3 and whose
  lens's field of view is recorded and between 1° and 120°, as the camera writes them). Their files store no photo
  alignment, so planck places the thermal image as fitted on testo 883 files (with the 30° lens the photo is 1.94
  times as wide; with another lens the ratio follows its field of view) and checks it for parallax as for FLIR
  files; a note says so. Other Testo models of this layout still have none. An analysis saved for a testo 883 file now keeps its
  alignment (`alignment`), which older planck versions refuse for that file. The status bar and `align.check` say
  "Alignment kept" instead of "Camera alignment kept".

  Changes a default: on testo 883 files the Overlay view, edges and the automatic parallax check are available, so
  an Overlay view or edges chosen for the session now apply to them too, and the parallax check runs for them.
- Sensor logs (roadmap P2, #67): a data logger's CSV of the inside air (temperature and humidity) and the outside
  air gives each thermogram its climate at its capture time, linear between the readings around it if they are at
  most 30 minutes apart (changeable), with a clock offset for a logger that runs behind or ahead (Load sensor log… on
  the Climate card, or `climate.loadLog`, its columns named by header or number; Take climate, `climate.fromLog`;
  `climate.removeLog`). A file with a climate of its own keeps it. The climate taken is saved with the analysis, with
  `climate`'s new `from` naming the log, and the report says it came from there instead of "given by hand"; an
  analysis project remembers the log (`sensors`) and loads it again when opened. Older planck versions refuse an
  analysis with `climate.from` and a project with `sensors`. Only files that carry a capture time (FLIR's
  radiometric JPEGs) can take a climate from a log.
- Changes a default: an analysis whose climate came from a log (`climate.from`), or a project that names a sensor log
  (`sensors`), is refused by older planck versions.
- Leaving an analysis project (Close project, or opening a file it doesn't list) puts away the sensor log it named.
  A climate set through `Session::set_climate` moves a range that follows the climate, as `climate.set` does.

## 0.4.0 (2026-12-10)

A tool pane with tools that stay chosen and cursors drawn for them; the report as a tab beside the thermal image,
its blocks drawn on the page from the pane, and saved as PDF; building physics with the outside air: fRsi, the
surfaces at risk of mould or condensation, insulation alarms and a colour range fitted to the climate; files closed
from their tab; and an MCP server that serves the folder it is started in.

- A tool pane on the left, as in an image editor. It holds Select (A), Hand (H, or Space held), Zoom (Z), and the
  measurement tools: Spot (S), Box (B), Ellipse (E), Polygon (G), Line (L), Polyline (P) and the magic wand (W).
  Related tools share a slot showing the one last chosen. A right click, a click on its corner mark, or holding it opens the others.
  - `ui.tool {tool}` chooses a tool; `ui.tools {on}` shows or hides the pane, as View › Window › **Tools** does.
  - The Box and Ellipse tools draw by dragging. The Zoom tool zooms in on a click, out on Alt+click, and to a dragged
    rectangle.
  - Over the picture a measurement tool's cursor is drawn by planck: a crosshair open at its point with the tool's
    sign. It is dark over light colours and light over dark ones. The Polygon cursor fills when a click would close
    the polygon. A box or ellipse being drawn, or resized by a corner, shows its size in pixels beside the pointer.

  Changed defaults:
  - The pane is shown, and its choice is kept.
  - A tool stays chosen after each shape until another is chosen or Esc goes back to Select. Line, Polyline, Polygon
    and the magic wand used to draw one shape, or stay until stopped.
  - A tool stays across files and while the report shows; it goes back to Select where it can't be used (the visible
    photo shown, say).
  - The measurement tools and the magic wand wait while a folder search looks (a click would add to the file being
    left). The wand is no longer stopped by stopping the search, by another file or by showing the report.
  - The ribbon no longer has Spot, Box, Ellipse, Polygon, Line, Polyline or Magic wand. They are in the pane;
    `ui.drawLine`, `ui.drawPolyline` and `ui.drawPolygon` choose those tools (choosing one again no longer stops it;
    a shape begun stays); `ui.wand` turns the Magic wand tool on, or off to Select, as before.
  - Under the Box or Ellipse tool, a drag that starts on a measurement draws instead of moving it. Under Select
    nothing changed.
  - The image's own gestures are the Select tool's: a double-click adds a spot, Shift+drag draws a box,
    Ctrl+Shift+drag (Cmd+Shift+drag on a Mac) an ellipse, and a drag moves a measurement only under Select. Under Hand a drag pans, under Zoom
    it zooms, under Spot a click places one.
  - `ui.wand {"tolerance": …}` without `on` only sets the tolerance. Before, it also turned the wand on (showing
    the thermal image) or off.
  - Esc, when nothing else is to close, goes back to the Select tool.
  - Over the picture, a measurement tool's or Zoom's cursor replaces the system crosshair.
- The report is a tab beside the thermal image (Thermal image | Report over the picture; Export › Report… and
  `ui.report` open it, its × or a middle click closes it, as `ui.closeReport` does), its settings in the inspector
  as cards before the image's: Report (Save report… and the paper), Blocks, the chosen block, Layout and Notes on
  the report. A block chosen on the page has its card scrolled into view; the arrow keys move it 1 mm (10 mm with
  Shift), Delete removes it, Esc lets it go. Choosing one of the picture's tools (by its key or `ui.tool`) shows the
  thermal image again. Changed defaults: Export › Report… opens a Report tab with its settings in the inspector,
  instead of a floating window; Esc on it lets the chosen block go instead of closing it;
  showing it discards a line, polyline or polygon begun on the picture (it was kept before),
  shows the inspector if it was hidden; with a block chosen on it, the arrow keys move the block instead
  of going to the previous or next file; choosing Line, Polyline, Polygon or the magic wand while it shows switches
  to the thermal image (the report window used to stay open over it); Esc while the viewer asks whether to save the
  analysis only closes the question (it used to close the profile window or stop a search as well).
- The report's blocks in the tool pane: while the Report tab shows, the pane holds Select and the blocks, grouped as
  text (title, text, notes), pictures (thermal image, photo, overlay, colour bar), tables (measurements, differences,
  formulas), charts (profile, histogram) and the file (parameters, source), each with its own icon: a page with its
  heading (Title), lines with a text cursor (Text), a note (Notes), the palette's bands (Colour bar), a table
  (Measurements), Δ between a hot and a cold spot (Differences), ƒ (Formulas), bars on axes (Histogram), sliders
  (Parameters), a camera (Source). Each block is a tool, as the measurement tools are on the picture: chosen in the
  pane, it is drawn on the page by a drag, from where it is pressed to where it is let go (kept on the page), or
  placed at its usual size by a click; it stays chosen until Select or Esc. Each slot shows the kind last chosen from
  its group; a right click, a click on its corner mark or holding it opens the others (`docs/report.md`). On the
  Report tab the picture's tools' keys still choose them and show the thermal image. Changes a default: the
  provenance block is called Source in the viewer and headed "Source" on the page (it was "Provenance"; its kind in
  layouts and templates is still `provenance`).
- Report pages as PDF (roadmap P6): the Report card's *Save report…* offers PDF, preselected, beside PNG and JPEG, and
  `planck-cli report -o page.pdf` and `export.report` with a `.pdf` path save one. The page lays out exactly as the
  picture does. Its text stays text in the same fonts (embedded as subsets, searchable and copyable), lines and plots
  are vectors, and the pictures are embedded losslessly at their own resolution, a thermal image's pixels kept
  square. The same page gives the same file (`docs/report.md`, PDF). New dependencies: `pdf-writer` and `subsetter`
  (MIT OR Apache-2.0). Changed defaults: the viewer's report export preselects PDF instead of PNG.
- Building physics, fRsi and the surfaces at risk of mould or condensation (roadmap P2, #67): the outside air's
  temperature given with the inside climate (`climate.set`'s `outside`; in the viewer, the Climate card's Outside air)
  gives each surface's temperature factor fRsi (as EN ISO 13788 and EN ISO 10211 define it), under the pointer in the status bar, in
  formulas (`outsideAir`, a measurement's `.frsi`), and as an fRsi map to export (`export.frsi`; Export › fRsi…; a
  32-bit float TIFF marked so that planck never opens it as temperatures, though planck 0.3 and earlier would, or
  plain CSV), with the minimum fRsi worked
  out as EN ISO 13788 does; from one thermogram, these are an indicator, not an assessment to that standard. A surface is at risk at or below the critical surface temperature: where the inside air reaches the
  surface humidity limit (80 % for mould by default, EN ISO 13788's critical surface humidity; 100 % the dew point), or with an fRsi limit given,
  where fRsi falls to it (`risk.set`). The surfaces at risk can be shown in cyan on the picture and the colour bar, and
  each measurement gives its share at risk (its row, formulas' `.atRisk`). Saved in the analysis (`climate`'s
  `outside`, `risk`); the report shows the cyan too, and its parameters block names the outside air, the minimum fRsi
  and what the cyan marks. MCP `inspect` and `planck-cli inspect` give the outside air, the minimum fRsi, the critical
  temperature and each measurement's share at risk; `temperature_at` and `planck-cli at` give fRsi
  (`docs/building.md`). Changed: `outsideAir` is a parameter's name in formulas, as `insideAir` is (a saved formula so
  named still opens); the Climate card, once a climate is given, has the outside air and the risk settings; the
  Export tab has an fRsi group once the outside air is given.
- The report's Parameters block names the inside climate when one is given for the dew point: "Inside climate:
  20.0 °C, 50 % (given by hand), dew point 9.3 °C", the temperatures in the unit shown. Changed defaults: none.
- Insulation alarms (roadmap P2, #67): with the inside climate, an alarm can check a measurement's statistic as its
  temperature factor fRsi (with the outside air) or as its difference to the inside air in kelvin, instead of its
  temperature (`measure.addThreshold`'s `on`: `frsi` or `insideDifference`; in the viewer a menu in the alarm's row,
  once a climate is given). The verdict allows for the reading's uncertainty, scaled the same way; without the climate
  it needs an alarm says "no climate". Changing what an alarm checks keeps its limit exactly where it lies on the
  temperature scale (a reading at the old limit stays on the same side), and the colour bar marks it there. Saved in the analysis (`thresholds`' `on`, left out for the temperature);
  `planck-cli inspect --alarm` takes it as `below:0.7:min:frsi`. Changes a default: an alarm row has the new menu
  when a climate is given; a limit typed in an alarm's row (on the temperature too) is given at Enter or when the
  field is left, not at each key; `planck-cli inspect`'s text writes an alarm's rule with its unit (`max above 60 °C`, as
  before) and a limit message says "a number (°C, fRsi or K)" where it said "a temperature (°C)".
- Fit to climate (roadmap P2, #67): once the inside climate and the outside air are given, the colour range can run
  from the outside air to the inside air, so smooth colours or even bands stand for fRsi 0 to 1 and thermograms taken
  on different days, each with its own climate, compare by colour (`range.climate`; Home › Range and the inspector's
  colour scale). The range follows the climate as it changes and as the next file brings its own; without a climate
  it stays where it was. Fit to image or a range set by hand ends it. Saved with the colour scale as `scale`'s
  `climate` (planck versions from before it refuse such an analysis); `planck-cli render` uses the saved climate's
  span. The default range is unchanged: it follows the image.
- Choosing Fit to image by hand on a file whose analysis set it now counts as a choice: it goes on to the next file.
  Before, the next file went back to the range from before the analysis. (Fit to climate does the same.)
- Close the file: the **Thermal image** tab over the picture is shown whenever a file is open, with a × that closes
  the file (also File › *Close*, Ctrl+W, or a middle click on the tab). Its report closes with it. With changes to
  the analysis not saved, planck first asks whether to save them, as before opening another file. Nothing is shown
  then, and no folder is browsed; an open project stays open. The new engine command `file.close` does the same in
  `planck-cli run` and MCP, without asking: changes not saved are let go of, so save them first (`analysis.save`)
  to keep them. Changes a default: a tab bar (Thermal image, and Report when open) is over the picture
  while a file is open, so the picture has about 30 points less height; Ctrl+W (Cmd+W) and a middle click on the Thermal image tab
  close the file (in a text field Ctrl+W stays the field's; in a browser the browser's tab closes, as before).
- A save question about leaving a file is no longer left to act on the next one when a browse begun earlier shows
  that file under it. What was asked about the file before (browsing on from it, closing it, applying an analysis to
  it) is dropped; quitting, or a file chosen or dropped to open, goes ahead at once. While the question is up,
  what would leave the file, save its analysis or paste into it waits for its answer (← / →, Ctrl+O, Ctrl+S,
  Ctrl+V, a dropped file, the macOS menu's items); quitting still goes ahead.
- On macOS, File › *Close* (Cmd+W) in the menu bar closes the file, as in the window, and is greyed out with no file
  open or while planck asks whether to save. Changes a default: Cmd+W closed the window, which quit planck; the
  window still closes by its button or Cmd+Q. The menu's Close Window item is gone.
- `planck-cli mcp` without `--read-root` or `--write-root` reads and writes in the folder it is started in. Claude
  Code starts it in the project's folder, so `claude mcp add --scope user planck -- planck-cli mcp` serves every
  project. Started without the flags in the home folder, a folder holding it or the file system's root, it refuses to start.
  Changed defaults: both flags are optional, defaulting to the current folder (they were required).

## 0.3.0 (2026-12-08)

Analyses saved beside the thermogram or together in projects; ellipses, polygons, the magic wand and hot and cold
spots; region statistics, histograms, differences, formulas, alarms and sizes on the object; measurement
uncertainty; local parameters, emissivity masks and images; isotherms, transparency and discrete colours; CSV
exports and `planck-cli compare`; report pages laid out in the viewer; an MCP server for AI agents; the dew point and
surface humidity.

- The copyright is held by Dominik Strebel and planck contributors (`LICENSE-MIT`), and the About window says so.
  Changed defaults: none.
- Report window (roadmap P6), Export › Report…: the report page as it will be saved, its blocks chosen, moved and
  resized on it with the pointer (in 0.5 mm steps, kept on the page) or by number, added, brought to the front and
  removed; beside it Save report… (PNG or JPEG), the paper, a title's or text's text, the measurement of a profile or
  histogram, the notes, and templates (in a browser, the page's picker and downloads). Pages of any size: custom
  paper (`{"width", "height"}` in mm, 10 to 1000), fitted to its blocks (`report.fitPage`, *Fit to blocks*: a page of
  only the thermal image and the colour bar becomes a picture of just those), the resolution (`dpi`, 72 to 600,
  `report.dpi`) and text sizes for the page and each block (`textScale`, `report.textScale`); `planck-cli report`
  takes `--paper WxH`, `--dpi`, `--text-scale` and `--fit`. A new block, `overlay`: the photo with the thermal image
  inset as the Overlay view shows it, the measurements outlined and named on it. The thermal and overlay
  blocks now follow the view's edges and Smooth pixels too. A default layout for files
  without one of their own: `report.setDefault`, kept in the viewer's settings (`reportTemplate`). The blocks now
  draw through one interface in millimetres (pixels from `report::raster`), so a PDF can later give the same page as
  vectors; the colour bar is one picture instead of hundreds of slivers. Changed defaults: the report's thermal
  image follows the view's edges and Smooth pixels (before: always without edges, each pixel sharp).
- Building physics, the dew point and surface humidity (roadmap P2, #67): the inside air's temperature and relative
  humidity given by hand (`climate.set`, `climate.clear`; in the viewer, the inspector's Climate card), saved in the
  analysis as `climate`. From them, the dew point (Magnus form, Alduchov and Eskridge 1996, −40 to 50 °C) and each
  pixel's surface relative humidity, shown in the status bar under the pointer, read by formulas (`insideAir`,
  `insideHumidity`, `dewPoint`, a measurement's `.surfaceRh`), and exported as a surface humidity map
  (`export.surfaceHumidity`; Export › Surface humidity…; in per cent, a 32-bit float TIFF marked so that it is never
  opened as temperatures, or plain CSV). MCP `inspect` gives `climate` and `temperature_at` `surface_humidity`; `planck-cli inspect` and
  `at` give them from the saved analysis (`docs/building.md`). Changed: the inspector has a Climate card, closed
  until a climate is given (hide it with `ui.card`); `insideAir`, `insideHumidity` and `dewPoint` are parameters'
  names in formulas: typed bare, they are the parameter (a measurement or formula so named is written in quotes), and
  a new formula can't be named so; a saved one so named still opens and keeps its name.
- The MCP server over HTTP: `planck-cli mcp --listen ADDR:PORT` speaks MCP's Streamable HTTP on `/mcp`, for a
  client that connects to a running server rather than starting one. It needs a token of at least 32 characters
  (visible ASCII) in `PLANCK_MCP_TOKEN` (sent as `Authorization: Bearer …`), listens only on this machine unless `--allow-remote` is
  given, refuses requests from web pages (`Origin`) and, on loopback, any `Host` that isn't this machine, and serves
  one client at a time (`initialize` starts a new session with an `Mcp-Session-Id`). Without `--listen`, nothing
  changes (docs/mcp.md).
- Report page (roadmap P6): one picture of the open thermogram on A4 or US Letter paper (portrait or landscape) at
  300 dpi, laid out from blocks placed freely: the title, the thermal image with its measurements outlined and
  named, the photo, the colour bar (alarm limits marked), the measurements' table (± uncertainty, size, alarms),
  differences, formulas, a profile, a histogram, the parameters and where they come from, the provenance (the file's
  SHA-256, camera, date, planck's version) and notes. Drawn in software, so the viewer, `planck-cli report` and the
  MCP server's `report` tool give the same pixels; a block never draws outside its rectangle, and what does not fit
  says how much more there is. The layout and notes about the image are kept with the analysis (`report`, `notes`,
  written only when set; still version 1), and layouts in template files (`….planck-report.json`). Commands
  `notes.set`, `report.set`, `report.paper`, `report.loadTemplate`, `report.saveTemplate`, `export.report`;
  `planck-cli report FILE -o page.png [--paper a4|letter] [--landscape] [--template T] [--notes TEXT]`; MCP
  `inspect` gives `notes` and `report`. The viewer's page editor follows. Changed defaults: none.
- Emissivity image (roadmap P1): one emissivity per pixel, from 0.01 to 1, imported from a single-band TIFF, a
  grayscale PNG or a CSV file of the image's size (`mask.importEmissivity`; in the viewer, Import emissivity image… in
  the Emissivity mask section, the page's picker in a browser), removed with `mask.removeEmissivity`. Each pixel it
  gives one is read with that emissivity; it lies under the mask's regions and the measurements' local parameters,
  which win where they cover a pixel. No uncertainties are propagated for its pixels. Saved whole in the analysis as
  `emissivityImage` (compressed), so it reopens without the file it came from; shown by MCP `inspect` and
  `temperature_at` (`emissivity_image`), `planck-cli inspect` and `at`, and the status bar; a reading's provenance
  tells where it is read with it (`partlyEmissivityImage` in the measurements export's JSON,
  `partly_emissivity_image` in MCP and the CLI). Changed defaults: none for files without an emissivity image.
- Emissivity masks (roadmap P1): regions of the image read with their own emissivity (and reflected temperature or
  distance where given), giving no readings of their own. They make the picture, so its colour scale, the pointer
  and every measurement without local parameters read them; a measurement's own local parameters win over the mask,
  and where regions overlap the one listed last wins. Commands `mask.add`, `mask.fromMeasurement` (a box, ellipse or
  polygon measurement, a magic wand's region included, made a region), `mask.set` and `mask.remove`; in the viewer,
  the Parameters card's Emissivity mask section, the regions' dashed outlines on the image, and the status bar naming
  the region under the pointer. Saved in the analysis as `mask`; shown by MCP `inspect`, `temperature_at`
  (`mask`), `planck-cli inspect` and `at`; a reading's provenance names the regions part of it is read with
  (`partlyMasked` in the measurements export's JSON, `partly_masked` in MCP and the CLI). Changed defaults: none for
  files without a mask.
- Formulas read a measurement's size on the object: `Li1.length` (metres, a line or polyline) and `Bx1.area`
  (square metres, a box, ellipse or polygon), from the field of view and object distance (a measurement's own distance where it has one),
  in metres whatever the unit shown. They have no value without a size or for another shape (a spot has neither),
  and need no temperature. Changed defaults: none; an existing formula reads as before (`length` and `area` were
  refused as statistics).
- A Claude Code review of a pull request runs on request only: comment `/claude-review` on it, or add the
  `claude-review` label.
- Physical size (roadmap P1, physical distance and area): a measurement's length or area on the object in metres,
  and a spot's pixel width, from the lens's horizontal field of view and the object distance (pinhole camera, flat
  object facing it). Each comes from the file (FLIR stores both, Testo the field of view, InfraTec a distance) or is
  given by hand; the distance is the object distance in use, a measurement's own local distance where it has one,
  and is set as a parameter where it is one (a distance by hand is then refused). Without them there is no size, and
  the viewer says why. The inspector's Measurements card has a Size line (field of view, distance, `1 px = …`), and a
  measurement's hover text gives its size. Command `size.set` (`fov`, `distance`; `null` for the file's);
  `planck-cli inspect --size "fov=DEG,distance=M"` (`scale:` and `size` lines; `size` in `--json`). The saved
  analysis keeps the values given by hand (`size`, written only when there are any; still version 1), the
  measurements export's JSON has each measurement's `size` and the image's scale, its CSV `pixel_m`, `length_m`,
  `area_m2` columns, and the MCP server's `inspect` gives them. Changed defaults: for a file with a field of view and
  distance (FLIR's), the measurements export gains those columns and fields, `planck-cli inspect` a `scale:` line
  and `size` lines, MCP `inspect` the `size` fields, and a measurement's hover text its size; the Measurements card
  has a Size line when there are measurements.
- Each measurement tells where the parameters of its reading come from (roadmap P1, parameter provenance): for each
  one its value and whether it is the file's, changed (with the file's value) or local, and for a measurement
  without local parameters the measurements whose local parameters part of it is read with. The viewer shows what
  isn't the file's on hover over a reading in the Measurements card ("Read with the file's parameters, except …";
  nothing added to the card itself), and with the pointer on the image the status bar names the measurement whose
  local parameters the pixel under it is read with, as MCP `temperature_at` and `planck-cli at` do
  (`local_parameters_of`); the measurements export's JSON has `readWith`, MCP `inspect` and `planck-cli inspect
  --json` have `read_with`, and `planck-cli inspect` prints a line under a measurement where any parameter isn't the
  file's or part of it is read with another's local parameters (it replaces the "read with local …" line). Changed
  defaults: the measurements export's JSON has one more key per measurement of a radiometric file; the CSV is
  unchanged.
- The picture uses local parameters: each pixel inside a measurement with local parameters is read with those, and
  where several cover a pixel the one listed last is taken (roadmap P1, overlapping regions). What is shown, the colour
  scale's range while it follows the image, the temperature under the pointer and its uncertainty (also a copied
  temperature, MCP `temperature_at` and `planck-cli at`), the Image card's statistics, the hottest and coldest pixel,
  the whole image's histogram, hot and cold spots, the magic wand, the temperatures saved, a comparison and the
  uncertainty map read them, and so does every measurement without local parameters. A measurement with local
  parameters still reads with its own throughout its shape. Changed defaults: none while no measurement has local
  parameters; with them, the picture, the range, the pointer's temperature, the saved temperatures and the readings of
  measurements around them change as described.
- Alarm thresholds (roadmap P1, configurable temperature thresholds): a named limit above or below which a
  measurement's maximum, minimum, mean or median raises the alarm, for every measurement or the ones chosen. Each
  measurement it checks is crossed, clear, or undecided where the limit lies within twice the reading's standard
  uncertainty (k = 2; the median is checked as it is); a measurement with local parameters is checked as it is read.
  **+ Alarm** in the inspector's Measurements card (or Measure › Alarm) adds one; its statistic, side, limit, the
  measurements it checks and its name are set in the card, and its ✕ removes it. A measurement's row and its label
  on the image show ▲, ▼ or ? for the alarms it raises; the colour bar marks each limit. Removing a measurement
  removes the alarms that checked only it. Commands `measure.addThreshold`, `measure.setThreshold`,
  `measure.removeThreshold`; `planck-cli inspect --alarm "[NAME=]above|below:TEMP[:STAT][@A,B,…]"` (`thresholds` in
  `--json`). The saved analysis keeps them (`thresholds`, written only when there are any; still version 1), the
  measurements export's JSON holds them with each measurement's verdict and its CSV an `alarms` column, and the MCP
  server's `inspect` gives them. New icon Alarm. Changed defaults: the Measure tab's Add group has one more button,
  so the groups after it move right; the Measurements card has one more add button.
- A measurement can be read with local parameters, an emissivity, reflected temperature and distance of its own
  instead of the image's, for an object unlike the rest of the scene (`measure.setParameters`,
  `measure.clearParameters`, Local parameters in the Parameters card). Its reading, histogram, profile,
  uncertainties, differences, formulas and copied readings use them; the saved analysis keeps them (`parameters` on
  the measurement), copied measurements carry them (`measure.add` takes `parameters` per item), the statistics saved
  tell them (`local_…` columns in CSV, `parameters` in JSON), and MCP's `inspect` shows them. Changed: nothing by
  default; an analysis with them is refused by an older planck.
- The uncertainty tools are optional: View › **Uncertainty** (`ui.uncertainty`, saved for the next start as
  `uncertainty` in the settings) shows the Uncertainty groups on the Measure and Export tabs and the ± column of the
  Parameters card. They show anyway while uncertainties are given, so those can be changed or cleared, and
  **Uncertainties…** (`ui.uncertainties`) turns them on where they are hidden. Changed defaults: the uncertainty tools are hidden until
  turned on, so the Measure and Export tabs are narrower and the Parameters card has no ± column.
- Custom formulas (roadmap P1): a named number worked out from the measurements' statistics (`Bx1.max`, `Sp1`,
  `m[0].p95`, …, also `std`, `var` and `pixels`), the file's parameters (`emissivity`, `reflected`, `air`, …), the
  formulas above it, numbers, `+ - * / ^`, brackets and `abs`, `sqrt`, `pow`, `min`, `max`, `avg`, with temperatures
  in the unit shown. The grammar and rules are in `docs/measurements.md` ("Formulas"). **+ Formula** in the
  inspector's Measurements card (or Measure › Formula) adds one; its name and text are typed into, its ✕ removes it,
  and renaming a measurement renames it in every formula. Removing a measurement or formula removes the formulas that
  use it. Commands `measure.addFormula`, `measure.setFormula`, `measure.removeFormula` (the last two check the
  formula's name when given it as `of`); `planck-cli inspect --formula "[NAME=]EXPR"` and `--unit c|f|k`, the unit
  formulas count temperatures in (`formulas` and `formula_unit` in `--json`). The saved analysis keeps them
  (`formulas`, by place, written only when there are any; still version 1), the measurements export's JSON holds them
  with `unit.formula`, and the MCP server's `inspect` gives them with `formula_unit`. Formulas count toward the 16 MiB
  a saved analysis may hold: one that would pass it is refused. A refusal quotes at most 40 characters of what was
  typed or read. New icon Formula. Changed defaults: the Measure tab's Add group has one more button, so the groups
  after it move right; the Measurements card has one more add button.
- Changelog entries wait in `changelog.d/`, one file per change, so pull requests open side by side don't conflict
  in `CHANGELOG.md`; `cargo xtask changelog` moves them into it when cutting a release, and `cargo xtask ci` checks
  their form. Changed: a change no longer edits `CHANGELOG.md` directly (`changelog.d/README.md`).
- MCP: `inspect` tells whether each measurement is the camera's own (`camera`), whether the breaks were placed by hand
  (`breaks_placed`) and whether the photo's alignment is kept with the analysis (`alignment_stored`), as a saved
  analysis does. A test now fails when a saved analysis can hold something `inspect` doesn't show: the analysis
  reader's keys are listed in `planck_engine::analysis::keys`, and each must have its place in `inspect`.
- Analysis projects (roadmap P1): *New project…* on the File menu saves the open file's folder (or the files named)
  with each one's analysis as one `NAME.planck-project.json`, beside or above the thermograms (paths relative to it,
  so the folder moves with it). While a project is open, the header names it, the folder strip and ←/→ go through
  its files, each opens with the project's analysis instead of its sidecar, and *Save analysis* writes into the
  project; the thermograms and their sidecars are not written. *Open project…*, *Add files to the project…* and
  *Close the project*; commands `project.new`, `project.open`, `project.add`, `project.remove`, `project.close`;
  `planck-cli … --project PATH` (`run` saves into it). Layout in `docs/analysis.md`. Changed defaults: the File menu
  has a project section (not in a browser), so Export picture and what follows it sit lower; opening a file the
  project doesn't list (File › Open, a drop) closes the project.
- MCP server for AI agents: `planck-cli mcp --read-root DIR --write-root DIR [--open FILE]` serves planck over the
  Model Context Protocol on stdio. Its tools list and run the engine's commands by id, inspect the open file, read a
  pixel, a profile or a histogram, and return the picture as an image. Files are read only from the read root and
  written only to the write root; the server refuses to start without both (docs/mcp.md). It lives in the new crate
  `crates/mcp` (L2); analysis projects aren't offered over it. Changed: the viewer's crate `ui-egui` moves from L2
  to L3 in `cargo xtask layers`.
- Temperature differences (roadmap P1): one measurement's maximum, minimum, mean or median less another's (or less
  another of its own), in kelvin. **+ Difference** in the inspector's Measurements card (or Measure › Difference)
  adds one from the selected measurement; each side is picked below it, its ✕ removes it, and removing a measurement
  removes its differences. Commands `measure.addDifference`, `measure.setDifference`, `measure.removeDifference`;
  `planck-cli inspect --difference "A [STAT] - B [STAT]"` (`differences` in `--json`). The saved analysis keeps
  them (`differences`, written only when there are any; still version 1) and the measurements export's JSON holds
  them. Rules in `docs/measurements.md`. Changed defaults: the Measure tab's Add group has one more button, so the
  groups after it move right; in the Measurements card the add buttons wrap onto a second line in a narrow pane.
- Parameters with no number in a field the file doesn't use (a FLIR file's window temperature when its window lets
  everything through) count as the file's: "Reset to the file's values" no longer shows for them, the Parameters
  card no longer sends an empty change every frame, saving the analysis is no longer refused for parameters left
  as they were, and going back to a saved analysis no longer recomputes the temperatures for nothing.
- The `ui_shot` script step `click` takes `"right": true` (a right-click on the control with that label); the menu
  screenshot script uses it, so it no longer depends on where the inspector's cards are.
- Isotherms (roadmap P1): *Isotherm* on the inspector's colour scale shows the temperatures in a band (*from* and
  *to*, both included; one end off: all above or all below the other) in one colour, green unless another is
  picked beside it. The band comes before the transparency thresholds (shown even past one), is
  drawn on the colour bar, and shows in both views and in saved pictures. Command `scale.isotherm` (`on`, `from`,
  `to`, `colour`); `planck-cli render --isotherm FROM,TO --isotherm-colour '#rrggbb'`. The saved analysis keeps it
  (`scale.isotherm`, written only when on, so files without one stay as before), and copying the colour scale
  carries it. Changed defaults: `scale.set` (and pasting a colour scale) switches an isotherm off when it gives
  none, as it does the transparency thresholds; a saved analysis with an isotherm, and a colour scale copied with
  one, are refused by earlier versions of planck (an unknown key); the colour scale has one row more (two while an isotherm is on), so the
  cards below it start lower.
- Histograms (roadmap P1): the inspector's new Histogram card shows how the selected measurement's temperatures are
  spread, in 32 equal bins from its lowest to its highest (the whole image's when nothing, or a spot, is selected);
  hover a bar for its range and count. It can be hidden like the other cards (View tab, `ui.card` with
  `"histogram"`). `planck-cli inspect --histogram[=BINS]` prints the image's and each measurement's (1 to 1000 bins,
  32 by default; `histogram_celsius` and each measurement's `histogram` in `--json`). Rules in
  `docs/measurements.md`. Changed defaults: the measurements export's JSON gives each measurement a `histogram`
  (`lo`, `hi`, `counts`; still version 1); the inspector has one more card, shown unless hidden, after
  Measurements (on the View tab's list of cards, Parameters moves to the second column).
- Region statistics (roadmap P1): every measurement but a spot also gives its median, 5th and 95th percentile
  (interpolated linearly, as a spreadsheet's `PERCENTILE.INC`), standard deviation and variance (over all its pixels,
  divided by n), written down in `docs/measurements.md`. The inspector shows the median and standard deviation on a
  second line under each region's minimum, maximum and mean, the rest on hover; `planck-cli inspect` prints them
  below each region. Changed defaults: the measurements export has five more columns
  (`median_celsius,p5_celsius,p95_celsius,std_dev_k,variance_k2`, before the uncertainties) and fields (`median`,
  `p5`, `p95`, `stdDev`, `variance`; still version 1); copied readings have two more columns (`Median`, `Std dev`);
  `inspect --json` and `profile --json` readings carry `median`, `p5`, `p95`, `std_dev` and `variance`.
- Magic wand and hot and cold spots (roadmap P1): Measure › Magic wand, then a click on the image adds the pixels
  connected to it within a tolerance (±2 K unless set beside the button) as a polygon; each click adds one (a double-click's second click adds none), Esc or
  the button again stops. Measure › Hot spots and Cold spots add up to three regions of 4 pixels or more at or
  above the image's 95th (at or below its 5th) percentile, hottest (coldest) first, named `Hot1`, … and `Cold1`, …. The polygons
  read exactly the region's pixels (`docs/measurements.md`). Commands `measure.wand` (`x`, `y`, `tolerance`,
  `name`), `measure.spots` (`kind`, `threshold`, `count`, `min`) and `ui.wand`.
  Dragging a corner of a polygon moves every corner at that place with it (a traced region passes some twice).
  Changed defaults: a polygon given by a command or a saved analysis may have up to 20 000 corners (it was 1000;
  one drawn by clicking still stops at 1000). Adding measurements, or making one larger (a drag, `measure.setShape`), is refused when the analysis would then be too large to save (over 16 MiB).
- No export writes over a camera's thermogram under another name: an existing destination that holds a radiometric
  JPEG, an FFF container, an InfraTec IRB or a Testo BMT is refused by what it holds, whatever it is called (a hard
  link named `notes.txt` or `render.png`, say, or a command with `"format"` and any name). Before, only the open
  thermogram was refused this way. `planck-cli thumbnail` checks its output as the exports do (before, it checked
  only that it wasn't its own input). planck's own TIFF and 16-bit PNG exports, and ordinary pictures, are written over
  as before.
- Ellipses and polygons (roadmap P1): draw your own ellipses and polygon regions. Measure › Ellipse adds an ellipse
  in the middle of the view, or Ctrl+Shift+drag (Cmd+Shift+drag on a Mac) draws one; drag its outline to move it, a
  corner of its box to resize it. Measure › Polygon: click the corners; clicking the first again, a double-click or
  Enter closes it. Drag a corner to move it, an edge or the label to move the polygon. Both read the pixels whose
  centre lies inside (polygons by the even-odd rule), now written down for every shape in `docs/measurements.md`.
  Commands `measure.add` (`{"ellipse": [x1, y1, x2, y2]}`, `{"polygon": [[x, y], …]}`), `measure.addEllipse`,
  `ui.drawPolygon`; `planck-cli inspect --ellipse [NAME=]X,Y,W,H` and `--polygon [NAME=]X,Y;X,Y;X,Y…`. The saved
  analysis keeps them (`{"polygon": …}` is new in version 1), and copy and paste carry them.
  Changed defaults: the camera's ellipses are labelled like boxes (name, then maximum, minimum and mean, where only
  the maximum was shown), and can be moved and resized; copying all measurements now includes them. An ellipse or
  polygon that holds no pixel's centre, or an ellipse without width or height, is refused. An ellipse not on whole
  pixels (as some cameras store them) reads every pixel whose centre lies inside it, where those on its right and
  bottom edge were missed. Pasting all measurements fails, as with a box, when one of the camera's ellipses that
  reaches past its image doesn't fit on the other image. A box a camera stores backwards (negative width or height)
  reads its pixels, where it showed no temperature. Ctrl+Shift+drag (Cmd+Shift+drag) draws an ellipse, where it drew
  a box as Shift+drag still does. While a line, polyline or polygon is drawn and the shortcuts, About or export
  window is open, Esc closes the window and keeps the drawing (it cancelled the drawing), and Enter and Backspace
  leave the drawing alone (they ended it or took back a point).
- Temperatures can be exported as CSV (roadmap P1): text in °C, one image row per line, exact to the bit (each
  value the shortest decimal that reads back the same), `NaN` where a pixel has none. Separated by commas with a
  decimal point, by semicolons with a decimal comma (as Excel in German or French opens it), or by tabs. Export ›
  Temperatures… › CSV in the viewer, with a Separator box (a download in the browser), `planck-cli export FILE -o
  temps.csv [--separator semicolon]`, command `export.temperatures` with `.csv` or `"format": "csv"` and
  `"separator"`. `planck-cli compare` reads it back ([docs/formats.md](docs/formats.md)).
- The measurements' statistics can be exported (roadmap P1): one row per measurement with its name, kind, whether
  the camera stored it, pixel count, minimum, maximum and mean in °C at full precision, and with the parameters'
  uncertainties given, each one's standard uncertainty. As CSV for a spreadsheet (comma, semicolon with decimal
  comma, or tab) or JSON for a program (with the shapes and parameters). Export › Measurements… in the viewer
  (and the File menu; a download in the browser), `planck-cli export FILE --measurements -o stats.csv|stats.json`,
  command `export.measurements` ([docs/formats.md](docs/formats.md)). A JSON export writes over no saved analysis
  and no other JSON file but an earlier such export. Every reading in `planck-cli`'s JSON (`inspect --json`, `profile --json`) has a `pixels` count too. No export
  writes over a saved analysis under a name without `.json` either (Save Analysis As allows one): an existing file
  holding one is refused by its content, and so is an existing file that can't be read to tell (one that is
  write-only, say, was written over before; now the export fails with "cannot read … to check it").
- Export › Picture… and Temperatures… on the desktop ask for the format first, as in the browser, then open the
  save dialog with a matching name. Choosing a type in the save dialog left the suggested `.tiff` name, so the
  file was written as TIFF; now the file is written in the format chosen, and a name not ending in its extension
  (`.csv` for CSV, say) is refused with a message, so another kind of file (another thermogram, a saved analysis)
  can't be picked and written over.
- No export (temperatures, picture, profile CSV, profile plot) writes over a `.json` file: a saved analysis may
  have any name ending in `.json`, and none of these is JSON (the measurements export, which may be, checks its own way).
- Uncertainty (roadmap P0): give the measurement parameters' standard uncertainties as you assume them (emissivity,
  reflected and air temperature, distance, humidity, window transmission and temperature) and planck propagates
  them to every temperature (first order, as the GUM describes it; each contribution from moving its input by its
  uncertainty, computed once per raw value). The Parameters card has a ± column for them (all but the window
  temperature, which the command and the command line take); readings, the temperature under the pointer and the
  status bar show ± and, on hover, where it comes from; Measure › Uncertainty map shows each pixel's uncertainty
  (Thermal view), Export › Uncertainty map saves it as a 32-bit float TIFF in kelvin, marked as an uncertainty map
  so planck never opens or compares it as temperatures. They are kept while browsing, not for the next start. Commands `params.uncertainty`, `params.uncertaintyClear`, `view.uncertaintyMap`,
  `export.uncertainty`; `planck-cli --u-emissivity`, `--u-reflected`, `--u-air`, `--u-distance`, `--u-humidity`,
  `--u-window`, `--u-window-temperature` on `at` and `inspect` (± and the budget) and `export` (with
  `--uncertainty`, the map). Checked against derivatives taken independently and a Monte Carlo
  simulation (`docs/radiometry.md`, section 8). It is an estimate from the assumptions, not the camera's accuracy,
  and leaves out the calibration.
  Changed defaults: nothing is propagated until an uncertainty is given. The Parameters card's layout changes: it
  has three columns (name, value, ±) where it had two, whether or not uncertainties are given; each ± field shows –
  until one is typed, and the inspector keeps its width.

- The analysis can be saved (roadmap P1, project persistence). *Save analysis* (Home › File, the File menu,
  Ctrl+S / Cmd+S; command `analysis.save`) writes the measurements, measurement parameters, colour scale and photo
  alignment beside the thermogram, as `<file>.planck.json` ([docs/analysis.md](docs/analysis.md)). The thermogram
  is never written.
  - **Opening.** When the file opens again, the sidecar is applied, and the status bar says so. *File's own*
    (`analysis.revert`) returns to what the file holds, and *Apply analysis…* (`analysis.apply`) applies a sidecar
    from elsewhere.
  - **Matching.** A sidecar belongs to its image by a fingerprint of the sensor data, so a renamed copy keeps it.
    One saved for another image, by a newer planck, or damaged is reported and not applied, and a plain save
    doesn't write over it.
  - **Unsaved changes.** Leaving a file with changes not saved (another file, ←/→, the folder strip, quitting)
    asks: Save, Save as…, Don't save or Cancel. The header shows *● unsaved*.
  - **Read-only folders.** A save there fails with the reason, and nothing is written. *Save analysis as…*
    (File menu, Ctrl+Shift+S / Cmd+Shift+S) saves the analysis elsewhere, to apply with *Apply analysis…* or
    `--analysis PATH`.
  - **Browser.** Saving downloads the sidecar; a download counts as saved (the page can't see a cancelled browser
    dialog, and the status bar says so). A sidecar picked or dropped with its thermogram is applied when the file
    opens, also when the browser renamed it (it goes to the image it was saved for); picked alone, it applies to
    the file shown. Closing or reloading the tab with changes not saved makes the browser ask first.
  - **Command line.** `planck-cli` applies the sidecar next to the file in every command that opens one, except
    `thumbnail`. `--analysis PATH` takes another sidecar for the file named, and `--no-analysis` ignores them (`run`,
    `align` and `compare` too). `render`
    keeps the analysis's palette, fixed range, thresholds and alignment unless an option sets them.
  - **Safety.** planck never saves an analysis to a thermogram's name, and its temporary file never touches a file
    already there. A change made while another file is read keeps the file shown. An analysis's colour scale stays
    with its file and is not kept as a preference.

  Changed defaults:
  - `planck-cli` reads a `<file>.planck.json` beside the file and applies it. Before, there was no such file, so
    readings of files without one are unchanged.
  - A sidecar that can't be applied makes `planck-cli` exit with an error, except in `run`, which warns on stderr
    and goes on without it.
  - The viewer asks before leaving a file with changes not saved. Before, the changes were dropped silently.

- Compare with other software (roadmap P0): `planck-cli compare FILE REFERENCE` compares the temperatures pixel by
  pixel with a reference image of the same size (TIFF, 16-bit PNG, or a CSV export as camera makers' programs write
  it) and reports mean bias, mean absolute error, RMS error and the largest deviation with its pixel, each against
  the roadmap's software verification target (`--check` exits 1 unless all are met and every pixel with a
  temperature in either image was compared; `--json`). Command `measure.compare` (no viewer control yet).
  `docs/validation.md` describes the method and lists the references and their results; the published testo
  variants saved with other parameters hold the camera's temperatures exactly.

- Radiometry documented and verified (roadmap P0, mathematical verification): `docs/radiometry.md` states every
  equation from raw value to object temperature with its published source (the atmosphere model now included), its
  assumptions and its bounds, and a table of how much each parameter moves the result. Tests check planck against
  worked examples computed independently (`docs/radiometry-reference.py`), round trips over synthetic scenes to within
  0.001 K (1 620 generated per calibration; 2 981 checked, the rest lying outside the table), every pixel of generated
  files, and the behaviour at the limits.
  Parameters under which almost none of the object's radiation reaches the camera (`ε·τ·w` at the rounding of a
  double, e.g. very long distances in humid air) are refused with that reason, instead of giving no temperatures
  without one. Pixels left without a temperature are counted: in the file's notes when it opens, and in the status
  message when parameters change (pixels outside an InfraTec calibration table, which have none under any parameters,
  only in the notes). A fitted curve with F above 1 no longer gives a temperature from beyond the curve's pole for
  signals below its zero.
  Changed defaults: where parameters let almost none of the object's radiation reach the camera, `planck-cli` exits
  with an error and the viewer names the reason (before: both went on, with no temperatures and no reason).

- Transparency: temperatures below or above a threshold get no colour (Transparent below and Transparent above on
  the inspector's colour scale, each switched on and off). The photo shows through in the Overlay view, the
  background in the Thermal view; the colour bar shows those parts as a checkerboard with a line at each threshold.
  A saved PNG keeps them transparent; a saved JPEG shows the window's background in the Thermal view and the photo
  in the Overlay view. The thresholds are kept for the next start (saved once a drag of a field ends). Command
  `scale.transparent`; `planck-cli render --transparent-below` and `--transparent-above`.
  Changed defaults: a JPEG saved from the viewer shows the window's background wherever the picture has no colour,
  also pixels without a temperature when no threshold is set (before: black; the dark theme's background is near
  black).

- Copy range copies the whole colour scale: the range with the number of colours or the breaks placed by hand, and
  the transparency (`scale.set`, all or nothing). A range copied by an earlier planck still pastes. The number of
  colours and the thresholds pasted are kept for the next start, as when chosen.
  Changed defaults: a copied range is pasted with its colours, breaks and transparency (before: the range only).

- Discrete colours: the palette in 2 to 64 flat bands instead of a smooth gradient (Home › Colours, or Discrete
  colours on the inspector's colour scale, with − and + or any number). The breaks between the bands start even
  over the range and follow it. Once one is dragged on the colour bar (its markers) or typed in its field, the
  breaks stay where they are, also for the folder's next file; a right-click removes one, a colour more then splits
  the widest band and a colour fewer merges the narrowest, and Even breaks spreads them again. Each band takes
  the palette's colour at its middle. The picture, the colour bar and saved renders show the bands; thumbnails stay
  smooth. The number of colours is kept for the next start (the breaks placed by hand are not). Commands
  `scale.steps`, `scale.breaks` and `scale.even`; `planck-cli render --steps N` and `--breaks 20,25,30`.
  Changed defaults: none (smooth, as before).

- The inspector's Image card sets the range: the high and low as fields, Fit to image, and the colour bar between
  them, whose ends drag that bound and whose middle drags both; a double-click fits the range to the image again.
  They run `range.set` and `range.fit`, as the Home tab's Range group does; a reversed range (low above high) stays
  reversed.
  Changed defaults: the high and low are fields above and below the bar (before: labels in a row under it), the
  bar's ends show as handles, and the bar reacts to dragging and double-clicks (before: it did nothing); a
  double-click fits the range to the image, so a range set by hand is replaced.

- On macOS, a menu bar as Mac apps have: planck (About, Hide, Quit), File (Open…, Previous and Next File), View
  (Thermal, Overlay, Visible Photo, zoom, the inspector and the folder strip, Full Screen), Window and Help
  (Keyboard Shortcuts, with the menu search). Each item does what its ribbon control does and is greyed out when it
  can't now. The menu's keys: Cmd+O, Cmd+Q, Cmd+H, Cmd+Opt+H, Cmd+W, Cmd+M and Ctrl+Cmd+F; the other keys stay with
  the window.
  Changed defaults: on macOS the menu bar shows these menus (before: the windowing library's app menu only); Cmd+W
  closes the window, which quits planck, Cmd+M minimises it and Ctrl+Cmd+F makes it full screen (before: nothing);
  Cmd+O opens the file dialog also while a text field has the keyboard (before: not then).

- A right-click menu to copy and paste values, on the image (a measurement there, or anywhere) and on the
  inspector's Measurements and Parameters cards. Copy a pixel's temperature or the readings of one measurement or
  all (tab-separated, with a header, in the unit shown) for a spreadsheet; copy one measurement or all, the
  measurement parameters or the range, and paste them onto this or another image. Ctrl+V pastes them from the
  clipboard. Copies are one line of JSON, the command that sets the values again; `edit.copy` and `edit.paste` run
  them from scripts and `planck-cli run`. A pasted measurement in the very place of one already there (or pasted
  with it) is left out, one whose name is taken gets a number after it ("Pipe 2"); parameters a file can't take
  (distance, air temperature and humidity without an atmosphere model) are left out. A right-click on a
  measurement selects it, as a click does. The camera's ellipses are left out of a copy (they can't be added to a
  file), and the status bar says so. In copied readings, a name that starts like a spreadsheet formula (`=`, `+`,
  `-`, `@`) gets an apostrophe first, so a spreadsheet shows it as text.
  Changed defaults: V with Ctrl (Cmd on macOS) no longer switches to the visible photo; it pastes. Numbers in
  command parameters are read exactly as written (before, the last digit of a long one could differ).

## 0.2.0 (2026-12-05)

A folder strip for browsing, a Rainbow palette for every file, and a web page that says what planck is.

- A Rainbow palette for every file (`--palette rainbow`, Home › Palette): navy through blue, green, yellow, orange
  and red to pale cream, the look thermal cameras call rainbow, with planck's own colours. Before, that look was
  shown only for files whose camera stored such a palette.
- The folder strip: a band of thumbnails above the status bar for browsing the open file's folder (in a browser,
  the files given together). The open file is marked and kept in view; a click opens another (`file.openAt`), the
  wheel scrolls along it, and dragging its top edge resizes it. Thumbnails are made in the background, only for
  what the strip shows (on the desktop on threads, so the window never waits; in a browser one per frame). View ›
  Folder strip hides it (kept for the next start, `ui.strip`); a window too low for it shows none.
  `planck-cli thumbnail` writes the same picture.
  Changed defaults: the viewer shows the strip when the open file has others beside it (before: no strip; the
  canvas reached down to the status bar).
- The web page says what planck is: the planck logo turns while the app loads, above a short text about planck
  (shown to search engines and browsers without JavaScript too); a descriptive title and description, a preview
  picture and tags for link previews, and a `sitemap.xml` (to give to search engines' webmaster tools). The preview picture shows a made-up scene
  (`assets/social`).

## 0.1.0 (2026-12-04)

First version: see [README.md](README.md) for the feature list.

- The viewer and `planck-cli` run the same engine (`crates/engine`): every action is a command with an id.
  `planck-cli commands` lists them and `planck-cli run FILE --cmd ID[=JSON]` runs them, including the measurement
  window transmission and removing measurements, which the command line could not change before.
- The viewer has a light and a dark theme. It follows the system's, dark where the system reports none; the choice
  on the View tab is kept for the next start, and `planck --theme light|dark|system` picks one for a run.
- The viewer lives in its own crate (`crates/ui-egui`). Headless tests drive it through its accessibility tree,
  and `ui_shot` (an example in that crate) saves screenshots from a script without a window or display.
- The viewer's controls are in a ribbon: a header with quick access (open, previous, next, export, theme), tabs
  for Home, Measure, Photo, Export, View and Help, and an inspector pane of cards for the file. Icons are planck's
  own, drawn in code for both themes. New: a selected measurement (Rename, Remove on the Measure tab), zoom in, out
  and 1:1 (`+`, `-`, `1`), F2 renames, F1 lists the shortcuts, Ctrl+F1 (Cmd+F1 on macOS) minimises the ribbon, an About window, and
  the status bar shows the temperature under the pointer, the zoom and the alignment. The ribbon's and the
  inspector's state are kept for the next start.
- The viewer keeps the last palette and unit for the next start (`planck --palette` still picks one for a run), and
  the View tab chooses which of the inspector's cards show. A minimised ribbon opens over the picture rather than
  pushing it down; disabled ribbon buttons can be reached with Tab; the zoom shown counts the image's own pixels,
  also with edges.
- planck runs in the browser (`apps/planck-web`, published at https://pick2510.github.io/planck/ from `main`): the
  same viewer, with files picked or dropped (Previous and Next go through them), saving as downloads and settings
  in the browser's storage. The reading crate writes exports to bytes as well as files, and the engine opens files
  given as bytes. `cargo xtask web-parity` runs the engine's tests built for WebAssembly (WASI) and checks that
  planck-cli built for it gives exactly the same bytes as the native one for every result on every sample.
- Profiles: straight lines and polylines drawn on the image (Measure › Line and Polyline). Clicking one shows the
  temperature along it in a window, with its statistics, a mark that follows the pointer between plot and image,
  and saving as CSV or PNG. `measure.add` takes lines (`X,Y;X,Y`) and polylines (three or more points, or a list
  of `[x, y]`); `measure.saveProfile` writes the CSV; `planck-cli profile` prints it (or `--json`), and
  `planck-cli inspect` takes `--line` and `--polyline`. Readings and profiles take one sample per pixel step along
  the path. Lines and polylines can be dragged (whole, or by a point).
  Changed defaults: `measure.add` accepts lines and polylines (before: spots and boxes only); clicking a line, on
  the image or its name in the inspector, also opens its profile (before: it only selected it); a drag that starts
  on a line, the camera's too, moves it (before: it panned the picture, as the camera's boxes already moved).
- `cargo xtask layers` checks the crate layering; `cargo xtask ci` runs every check before a commit.
