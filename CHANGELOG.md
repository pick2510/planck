# Changelog

## Unreleased

- Custom formulas (roadmap P1): a named number worked out from the measurements' statistics (`Bx1.max`, `Sp1`,
  `m[0].p95`, …, also `std`, `var` and `pixels`), the file's parameters (`emissivity`, `reflected`, `air`, …),
  the formulas above it, numbers, `+ - * / ^`, brackets and `abs`, `sqrt`, `pow`, `min`, `max`, `avg`, with
  temperatures in the unit shown. The grammar and rules are in `docs/measurements.md` ("Formulas"). **+ Formula** in
  the inspector's Measurements card (or Measure › Formula) adds one; its name and text are typed into, its ✕ removes
  it, and renaming a measurement renames it in every formula. Removing a measurement or formula removes the formulas
  that use it. Commands `measure.addFormula`, `measure.setFormula`, `measure.removeFormula` (the last two
  check the formula's name when given it as `of`); `planck-cli inspect
  --formula "[NAME=]EXPR"` and `--unit c|f|k`, the unit formulas count temperatures in (`formulas` and
  `formula_unit` in `--json`). The saved analysis keeps them (`formulas`, by place, written only when there are
  any; still version 1), the measurements export's JSON holds them with `unit.formula`, and the MCP server's
  `inspect` gives them with `formula_unit`. Formulas count toward the 16 MiB a saved analysis may hold: one that would
  pass it is refused. New icon Formula. Changed defaults: the Measure tab's Add group has one
  more button, so the groups after it move right; the Measurements card has one more add button.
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
