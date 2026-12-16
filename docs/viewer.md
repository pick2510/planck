# Using the viewer

What the viewer does, feature by feature. The commands behind each action are listed by `planck-cli commands`; the
command line is in [cli.md](cli.md).

- **Temperature under the cursor** in °C, °F or K, and the image's minimum, maximum and mean
- **Palettes:** the camera's own palette stored in the file, plus hot metal, rainbow, turbo, inferno, magma, plasma,
  viridis, cividis, white hot and black hot; smooth, or in 2 to 64 flat colours (Home tab, or *Discrete colours* on
  the inspector's colour scale). The breaks between the colours start even over the range and follow it; drag one on
  the colour bar or type it to place it (the breaks then stay where they are when the range changes, also for the
  folder's next file), right-click one to remove it, and *Even breaks* spreads them again. Each colour is the
  palette's at the middle of its band. `planck-cli render --steps N` or `--breaks 20,25,30` does the same
- **Transparency:** *Transparent below* and *Transparent above* on the inspector's colour scale leave temperatures
  past a threshold without colour. In the Overlay view the photo shows through there, in the Thermal view the
  background; the colour bar shows those parts as a checkerboard. A saved PNG keeps them transparent, a JPEG shows
  the background (Thermal) or the photo (Overlay). The thresholds are kept for the next start. `planck-cli render
  --transparent-below 15 --transparent-above 45` does the same (a JPEG then shows black)
- **Isotherm:** *Isotherm* on the colour scale shows the temperatures in a band in one colour (green unless you
  pick another beside it); set the band's ends with *from* and *to*, and switch one off for all above or all below
  the other. It comes before transparency, so the band shows even past a threshold, and the colour bar shows it
  too; with edges on, the photo's edges lighten and darken it as they do the palette. It is
  saved with the analysis and copied with the colour scale. `planck-cli render --isotherm 40,60` (or `40,` or
  `,10`) `--isotherm-colour '#ff00ff'` does the same
- **Temperature range** fitted to the image, fitted to the climate (from the outside air to the inside air, fRsi 0
  to 1, so thermograms of different days compare by colour) or set by hand, on the Home tab or the inspector's colour
  scale: type the high and low, or drag the colour bar (an end moves that bound, the middle moves both; a
  double-click fits it to the image again)
- **Measurements:** the camera's spots, boxes, ellipses and lines with their temperatures, plus your own spots,
  boxes, ellipses, polygons, lines and polylines. The tool pane on the left holds the tools, each staying chosen until another is or Esc:
  click the image with the **Spot** tool (S) to add a spot (or double-click it with **Select**); drag with the **Box**
  tool (B, or Shift+drag) to draw a box, which shows its maximum, minimum and mean, and below them its median and
  standard deviation (hover them for the 5th and 95th percentiles and the variance); the inspector's Histogram card
  shows how the selected measurement's temperatures (or the whole image's) are spread. **+ Difference** (or Measure ›
  **Difference**) adds the temperature difference between two measurements, each side's maximum, minimum, mean or
  median picked below it. **+ Formula** (or Measure › **Formula**) adds a named formula over the measurements, the
  parameters, the measurements' sizes (`Bx1.area`, `Li1.length`) and other formulas, such as
  `(Sp1 - reflected) / (Bx1.max - reflected)`, in the unit shown
  ([grammar](measurements.md#formulas)). **+ Alarm** (or Measure › **Alarm**) adds an alarm threshold: a limit
  above or below which a measurement's maximum, minimum, mean or median raises it (or, with the inside climate, its
  fRsi or its difference to the inside air), marked on the measurement and the colour bar, and undecided where the
  limit lies within the reading's uncertainty
  ([alarms](measurements.md#alarms)). With the lens's field of view and the object distance, from the file or
  typed in the card's Size line, each measurement's hover text gives its length or area on the object
  ([size](measurements.md#size)). With the inside air's temperature and humidity typed in the Climate card (or
  taken from a data logger's CSV at each thermogram's capture time, between the readings around it), the dew point, each surface's relative humidity under the pointer, the formulas' `dewPoint` and `.surfaceRh`, and a
  surface humidity map to export; with the outside air's too, each surface's temperature factor fRsi and an fRsi map.
  The surfaces at risk of mould or condensation (80 % surface humidity by default, or an fRsi limit) can be shown in
  cyan, with each measurement's share at risk ([building physics](building.md)). Drag a spot, or a box's border or
  label, to move it; drag a box's corner to resize it. This works for the camera's boxes too, in the Thermal and
  Overlay views, for every file planck opens. Click a measurement on the image or its name in the inspector to select
  it (Measure tab: Rename, Remove); click its name in the inspector to rename it (Enter or clicking elsewhere applies
  the new name, Esc cancels); a name shows exactly as typed. Bare numbers stored by some cameras get their type prefix
  (`1` → `Sp1`). Changes stay on screen; the file is never modified.
- **Ellipses and polygons:** drag with the **Ellipse** tool (E, or Ctrl+Shift+drag on the image, Cmd+Shift+drag on a
  Mac); drag its outline to move it, a corner of its box to resize it. The **Polygon** tool (G): click
  its corners; clicking the first again, a double-click or Enter closes it. Drag a corner to move it, an edge or the
  label to move the whole polygon. Both show the same statistics as a box, read from the pixels whose centre lies
  inside ([measurements.md](measurements.md)).
- **Magic wand, hot and cold spots:** the **Magic wand** tool (W), then click the image: the pixels connected to the
  clicked one within the tolerance (±2 K unless set in Measure › Find) become a polygon. Each click adds one (a
  double-click's second click adds none). **Hot spots** and **Cold spots** add the warmest and coldest regions (at or
  above the image's 95th, or at or below its 5th percentile) as polygons `Hot1`, `Cold1`, ….
- **Profiles:** draw a straight line (the **Line** tool, L: click its start and end) or a polyline (the **Polyline**
  tool, P: click its points; a double-click or Enter ends it, Backspace takes back a point, Esc lets it go). Clicking one, on the image or in the inspector, opens its profile: the temperature along it against
  the distance (thermal pixels), with its maximum, minimum, mean and length. Hover the plot to mark the point on the
  image, or the line on the image to mark the plot. Save the samples as CSV, or the plot as drawn as PNG. Drag a line
  or polyline to move it, or one of its points to move that point.
- **Three views:** *Thermal*, *Overlay* (the visible-light photo with the thermal image inset where the camera
  places it; for testo 883 and 881 files, where planck's placement for that camera puts it) and *Visible photo*. Measurements and the cursor readout work on the thermal part of the overlay too.
- **Edges:** fine detail from the visible-light photo blended onto the thermal image (Thermal and Overlay view),
  with a strength slider. In the Thermal view the image is upscaled (up to 4×) so the edges stay sharp.
- **Parallax correction:** the camera's stored photo alignment (for testo 883 and 881 files, which store none, one planck
  fitted for that camera, [formats.md](formats.md#testo-bmt)) is right only at its calibration distance. planck
  checks it in the background by matching edge directions in both images and uses its own fit when that agrees
  clearly better (≥ 30 %). Fine-tune by hand with the X/Y shift.
- **Measurement parameters:** change emissivity, distance, reflected and air temperature, humidity and IR window
  transmission, and the temperatures are recomputed from the raw sensor values (radiometric JPEG, FFF and IRB files;
  BMT files store finished temperatures, so theirs stay as the camera computed them). A measurement can have a local
  emissivity, reflected temperature and distance, for an object unlike the rest of the scene; the picture, the colour
  scale and the temperature under the pointer read its pixels with them too (the one listed last where several overlap,
  [measurements.md](measurements.md))
- **Uncertainty:** give the parameters' uncertainties as you assume them (the ± column of the Parameters card) and
  every temperature shows the uncertainty propagated from them: ± on readings and under the pointer, an uncertainty
  map (Measure › Uncertainty map), saved as a TIFF. First-order propagation as the GUM describes it, checked
  against a Monte Carlo simulation ([radiometry.md](radiometry.md), section 8); an estimate from your
  assumptions, not the camera's accuracy. Off until you give an uncertainty; its tools (the Uncertainty groups on
  Measure and Export, the ± column) show once View › **Uncertainty** is on, and always while uncertainties are given.
- **Copy and paste values:** right-click the image, a measurement, or the inspector's Measurements or Parameters
  card. Copy a temperature or readings (maximum, minimum, mean, median, standard deviation) as text for a
  spreadsheet; copy measurements, the measurement parameters or the colour scale (the range with its colours, breaks, transparency and isotherm), and paste them
  onto another image (for example the next file in the folder;
  measurements must fit on it). Ctrl+V pastes them from the clipboard, also when copied in another planck window. A
  pasted measurement in the very place of one already there (or pasted with it) is left out; one whose name is taken
  gets a number after it. Every kind of measurement can be copied, the camera's ellipses too.
- **Save the analysis:** *Save analysis* (Home tab, File menu, Ctrl+S) keeps the measurements, measurement
  parameters, colour scale and photo alignment beside the thermogram, in `<file>.planck.json`. The thermogram is
  never written. When the file opens again, its analysis comes back, and *File's own* returns to what the file holds.
  Leaving a file with changes not saved asks first. Where the folder cannot be written, *Save analysis as…*
  (Ctrl+Shift+S) keeps it elsewhere, to apply with *Apply analysis…*. A sidecar saved for another image is reported, not applied. In
  a browser the analysis downloads; pick or drop it with its thermogram. Format:
  [analysis.md](analysis.md)
- **Analysis projects:** *New project…* (File menu) keeps several thermograms' analyses in one
  `NAME.planck-project.json`: the folder strip lists the project's files, each opens with its analysis from the
  project, and *Save analysis* writes into it. The thermograms and their sidecars stay untouched. *Open project…*,
  *Add files to the project…*, *Close the project*; `planck-cli … --project PATH`. Not in a browser.
- **Camera information:** model, serial number, lens, capture time, camera range, GPS position with a link to
  the map
- **Close the file** with the × on its **Thermal image** tab, File › *Close* or Ctrl+W (`file.close`): its report
  closes with it, and planck asks first whether to save an analysis with changes not saved. In a browser Ctrl+W
  closes the browser's tab instead: use the × or File › *Close*.
- **Browse a folder** with ← / →, or in the **folder strip** above the status bar: thumbnails of the folder's
  thermograms, made in the background, the open one marked; click one to open it, scroll with the wheel, drag the
  strip's top edge to make it taller (View › **Folder strip** hides it). Zoom with the scroll wheel, pan by dragging
- **Tool pane:** on the left, the tools (Select, Hand, Zoom, the measurement tools and the magic wand, by their
  keys A, H, Z, S, B, E, G, L, P, W; Space held pans). Related tools share a slot: right-click or hold it for the
  others. A measurement tool draws its own cursor over the picture. On the Report tab it holds the report's blocks
  instead, as tools: choose one, then drag on the page to draw it there (a click places it at its usual size); it
  stays chosen until Select or Esc. View › Window › **Tools** hides it.
- **Ribbon:** the controls in tabs (Home, Measure, Photo, Export, View, Help) with planck's own icons; hover a
  ribbon button for its shortcut, or why it cannot be used now. Ctrl+F1 (Cmd+F1 on macOS) or a double-click on a tab
  minimises the ribbon; F1 lists every shortcut. The inspector pane on the right holds the file's details,
  measurements and parameters; the View tab chooses which of its cards show. When minimised, a click on a tab opens
  the ribbon over the picture. On macOS the menu bar has planck's menus too (File, View, Window, Help), with the
  system's own items such as Hide, Minimise and Full Screen.
- **Light and dark theme:** follows the system (dark where it reports none), or chosen on the View tab; kept for the
  next start like the ribbon and inspector choices, the palette and the unit (`planck --palette` picks one for a
  run)
- **Export:** the current view as PNG or JPEG (exactly what is shown: view, palette, range, edges, alignment), and
  the temperatures as 32-bit float TIFF (°C), 16-bit PNG (centikelvin) or CSV text (°C, for spreadsheets)
- **Report page:** one page on A4, US Letter or paper of any size (or fitted to its blocks), as a picture at 72 to 600 dpi or as a
  PDF (text as text, pictures at their own resolution), with the thermal image and its measurements, the
  photo, the colour bar, the measurements' table, differences, formulas, a profile, a histogram, the parameters and
  where they come from, the file's source (with its SHA-256) and notes, each block placed freely; the layout and
  the notes are kept with the analysis, and layouts in template files (`planck-cli report`, commands `export.report`,
  `report.set`, `notes.set`; [report.md](report.md)). In the viewer, the Report tab beside the thermal image shows the page, laid out in the inspector:
  blocks are moved and resized on it with the pointer, added and removed, and a layout can be made the default
- **Compare tab:** the file shown beside another (View › Compare…, or a thumbnail's menu), in one colour scale over
  both, zoomed and moved together, the temperature under the pointer on both; registered on their content (Register,
  Adjust…) and their difference shown and saved (Difference; Export › Difference map…); the file shown's measurements
  read on both with their change, and the pair kept with the analysis (Compare… › Keep with the analysis)
  ([compare.md](compare.md))
- **Command line** (`planck-cli`) for scripts: inspect, read a pixel, render, export, a report page, check alignment,
  profiles along lines, and run any of the viewer's actions by id
- **AI agents** (`planck-cli mcp`): a Model Context Protocol server, so an agent such as Claude Code can open
  thermograms, run the viewer's commands, read temperatures and look at the picture, reading and writing only in
  the folders you give it ([mcp.md](mcp.md))

## In the browser

<https://pick2510.github.io/planck/> is the same viewer. Open files with the picker or drop them on the page
(Previous and Next go through the files given together); saving downloads the file; settings stay in the browser.
Releases also carry `planck-VERSION-web.zip` to host it yourself: any static web server can host it
(`python3 -m http.server` in the unpacked folder). To build it: `rustup target add wasm32-unknown-unknown`, then
`trunk build --release` in `apps/planck-web` (the site goes to `dist/web`).
