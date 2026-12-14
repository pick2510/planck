# Report page

A **report page** is one page of the open thermogram, laid out on A4, US Letter or paper of any size, saved as a picture (at 300 dpi unless set otherwise) or as a PDF ([PDF](#pdf)). It shows any of:

- the thermal image with its measurements;
- the photo;
- the overlay: the photo with the thermal image inset, and the measurements;
- the colour bar;
- the measurements' table;
- differences and formulas;
- a profile and a histogram;
- the parameters and the source (the file, camera and analysis the page comes from);
- notes and free text.

Each of these is a **block** placed and sized freely on the page.

The engine draws the page in software, with the same code everywhere, so `planck-cli report`, the MCP server's `report` tool and the viewer's Report tab give the same pixels. A page takes well under a second.

The page is drawn from what is open: the readings, the parameters as set, the view's palette, range, colours, transparency, isotherm, edges and smoothing, the photo alignment shown (with automatic alignment on, a saved page that shows the alignment, an overlay or edges, waits for the fit, so the viewer, `planck-cli` and MCP place the thermal image the same; the viewer's preview may show the stored alignment until its fit is done), the unit shown, and the analysis's notes. It is therefore reproducible: the same thermogram (under the same file name) with the same saved analysis, and no changes made since it was saved, shown in the same unit (°C, °F or K), with the same edges and smoothing, the same parameter uncertainties assumed and, when the analysis has no `report`, the same default layout, gives the same page. The analysis keeps none of these: the unit and the default layout are the viewer's preferences, edges and smoothing are how it is viewed, and the uncertainties are set for the session (`planck-cli` and MCP start with no edges, no smoothing and the built-in layout). The source block (`provenance`) also says where the analysis is kept and which planck drew the page, so a page from another place or another planck version differs there.

## Paper

| Paper | Size (mm) | Pixels, portrait |
|---|---|---|
| `a4` | 210 × 297 | 2480 × 3508 |
| `letter` | 215.9 × 279.4 | 2550 × 3300 |
| `{"width": w, "height": h}` | w × h, each 10 to 1000 (to 0.1 mm) | w × h at 300 dpi |

`landscape` swaps width and height.

- **Fitting the page to its blocks** (`report.fitPage`, *Fit to blocks*) makes the paper custom, exactly as large as the blocks with a margin around them (5 mm unless given), upright, and moves the blocks with it. A layout of only the thermal image and its colour bar then gives a picture of just those, at the page's dpi.
- **The resolution** (`dpi`) is 72 to 600 dots per inch, 300 unless set; the pixels are the paper's size times it. A page over 64 million pixels is refused (1000 × 1000 mm can be saved at up to 203 dpi).
- **The text size** (`textScale`) is a factor, 0.25 to 4, for the page and for each block; a block's text is drawn at the two multiplied. A block draws everything in it (text, lines, the gaps between, a plot's margins) that much larger, so it shows that much less: a table fewer rows, with "… N more" as usual. Pictures still fill the block.

## Layout

A layout is JSON. The saved analysis keeps it as `report` (see `docs/analysis.md`), and a template file keeps it to use again:

```json
{
  "paper": "a4",
  "orientation": "portrait",
  "dpi": 300,
  "textScale": 1,
  "blocks": [
    { "kind": "title", "at": [15, 15, 180, 12] },
    { "kind": "thermal", "at": [15, 30, 88, 66], "labels": true },
    { "kind": "histogram", "at": [107, 30, 88, 66], "measurement": "Socket" },
    { "kind": "text", "at": [15, 100, 180, 20], "text": "Seen from the street, 8 a.m.", "textScale": 1.5 }
  ]
}
```

- **`paper`:** `a4` (the default), `letter` or `{"width": w, "height": h}` in millimetres, as upright.
- **`orientation`:** `portrait` (the default) or `landscape`.
- **`dpi`:** 72 to 600 (default 300); written only when not 300.
- **`textScale`:** 0.25 to 4 (default 1); written only when not 1. Every block may have its own too.
- **`blocks`:** at most 100, drawn in order. A later block is drawn over an earlier one where they overlap.
  - **`kind`:** one of the kinds below.
  - **`at`:** `[x, y, width, height]` in millimetres from the page's top-left corner. Width and height are more than 0, and the block lies on the page (up to 0.05 mm over its edge is taken as rounding).

  Nothing a block draws reaches outside its rectangle.

| Kind | Shows | Options |
|---|---|---|
| `title` | The file's name, or `text` with the name below it; the date taken and the camera | `text` |
| `thermal` | The thermal image with the view's palette, range, colours, transparency (a light chequer shows through), isotherm and the photo's edges (where the file is aligned), and with the measurements' local parameters. Each thermal pixel is a sharp square, unless the view smooths them (*Smooth pixels*). The measurements are outlined in black under white, with their names on white tags unless `labels` is `false` | `labels` |
| `photo` | The visible photo, or a line saying the file holds none | |
| `overlay` | The photo with the thermal image inset, as the Overlay view shows it: placed by the alignment shown (the stored one, the automatic fit when it has run and is better, and the shift by hand), with the view's palette, range, colours, transparency (the photo shows through) and isotherm, edges and smoothing. The measurements are outlined and named as on `thermal`; a spot off the thermal image shown is left out, as in the viewer. A line says so for a file without a photo or an alignment | `labels` |
| `colourBar` | The colour scale over the range, as the image's colours are given (steps, transparency, isotherm), with ticks in the unit shown and the alarms' limits in red. Horizontal when the block is wider than high, else vertical, hottest at the top | |
| `measurements` | A table of each measurement's name, kind, minimum, maximum and mean in the unit shown (± the standard uncertainty when uncertainties are given, "± ?" where it could not be worked out; a spot has its one temperature as the mean), its size on the object when any measurement has one, and, when there are alarms, the ones it crosses (▲), else those undecided (?: the limit lies within the reading's expanded uncertainty, twice its standard uncertainty, or that uncertainty is unknown), else "not checked" (no alarm checks it), "clear" (every alarm that checks it is) or "no reading" (an alarm had no temperature to check) | |
| `differences` | Each difference, in K (°F for Fahrenheit) | |
| `formulas` | Each formula's name, value and text | |
| `profile` | The temperatures along a line or polyline, against the distance in pixels | `measurement`: its place (from 0) or name (case ignored; refused when two have it); by default the first line or polyline |
| `histogram` | How the temperatures are spread, in 32 bins | `measurement`: by default the whole image |
| `parameters` | Each measurement parameter and where it comes from: the file's, or set here with the file's value. Also each measurement's own parameters, the emissivity image (its file, how many pixels it gives and their range), the emissivity mask, the inside climate given for the dew point (its air temperature and relative humidity, and the dew point, in the unit shown), the outside air with the minimum fRsi, what the cyan marks where the surfaces at risk are shown (the critical temperature and its criteria, `docs/building.md`) and the size's field of view and distance | |
| `provenance` | Headed "Source": the file's name and format, the SHA-256 of the file as it was read when opened, the thermal image's size, the camera (with its serial number), when it was taken, its GPS position, the palette and range, where the analysis is kept (in a project, the file it was applied from or saved to, beside the file, not saved, or none; with "changes not saved" when there are) and planck's version | |
| `notes` | The analysis's notes | |
| `text` | Free text | `text` (required) |

- **What does not fit is cut, and says so.** A table, list or text that does not fit its block ends with a line such as "… 3 more measurements (see the measurements export)". In a block too low for even that line under its heading, the line takes the block's last line instead; a block lower than a line of text (about 3 mm) shows only part of it. A profile too long to sample whole (more than 100,000 samples along it) shows its start, and its heading says so. A name too wide for its column ends with "…".
- **When there is nothing to show, the block says so.** For example, a profile or histogram whose `measurement` is not there says `no measurement "…"`, and one that two measurements share says which name can't be told apart.
- **Text:** the blocks' texts together may be up to 10,000 characters. Line breaks are kept, and lines wrap at spaces. A `measurement` name has at most 64 characters, as a measurement's own.

### The default and the built-in layout

A file whose analysis has no `report` uses the **default layout**: the one chosen with `report.setDefault` (the viewer keeps it in its settings, `reportTemplate`, for the next start; at most 32 KiB of JSON), else the built-in one. `planck-cli` and the MCP server start with the built-in one.
- **A file's own layout stays its own.** Choosing a default never changes the layout an analysis has, and a layout set for a file is written to its analysis even when it is the default chosen here. So a saved analysis draws the same page wherever it is opened.
- **Only `report.set` with `null` (*Reset*) makes a file follow the default.** The built-in layout of A4 upright set while no default is chosen is not written either, as before: it is what an analysis without `report` gives everywhere.

The built-in layout, upright, top to bottom:
1. the title;
2. the thermal image and the photo side by side;
3. the colour bar;
4. the measurements' table;
5. the differences and the formulas side by side;
6. a profile and a histogram side by side;
7. the parameters and the source side by side;
8. the notes.

Landscape, the title runs across the top, with two columns below it:
- **left:** the images, the colour bar, the measurements' table, the differences and formulas, and the notes;
- **right:** the profile, the histogram, the parameters and the source.

The margins are 15 mm. It is laid out for each paper and either way up: `report.paper` on the built-in layout gives the built-in layout for that paper.

## Notes

Notes about the image are kept in the analysis (`notes`), up to 10,000 characters. They are shown by the `notes` block.

## Templates

A template file holds a layout to use on other images. It has the layout's keys and the mark `"planckReport": 1`. Its name ends in `.planck-report.json`.
- **Saving:** a template is saved only under such a name, and only over a file that is already a template. It is never saved over the open thermogram or its analysis.
- **Using:** loading a template sets the open file's layout, which its analysis then keeps.

## Commands

| Command | Does |
|---|---|
| `notes.set` | `text`: the notes; empty removes them |
| `report.set` | `layout`: a layout, or `null` for the default one |
| `report.paper` | `paper` (`a4`, `letter`, or `custom` with `width` and `height` in millimetres) and `orientation` (`portrait`, `landscape`; by default as it is). Blocks laid out by hand are scaled to the new page, each kept on it and at least 0.1 mm wide and high. The built-in layout becomes the built-in layout for that paper (A4 or Letter; on custom paper it is scaled) |
| `report.fitPage` | `margin` (millimetres, default 5, 0 to 50): the page fitted to its blocks |
| `report.dpi` | `dpi`: 72 to 600 |
| `report.textScale` | `scale`: 0.25 to 4; `block` (its place, from 0): that block's own, else the page's |
| `report.loadTemplate` | `path`: a template's layout for the open file |
| `report.saveTemplate` | `path`: the open file's layout as a template |
| `report.setDefault` | `on` (default `true`): the open file's layout becomes the default for files without one of their own; `false`: the built-in one is again |
| `export.report` | `path`: the page as `.png`, `.jpg`, `.jpeg` or `.pdf`. Never over the open thermogram, a saved analysis or a camera's file |

### `planck-cli report`

`planck-cli report FILE -o page.png` (or `page.jpg`, `page.pdf`) saves the page. It takes the layout from the analysis, or from `--template T.planck-report.json`. It takes these flags:
- `--paper a4|letter|WxH` (`WxH`: millimetres, e.g. `120x90`);
- `--landscape`;
- `--notes TEXT`;
- `--dpi N`, `--text-scale F`;
- `--fit MARGIN_MM`: the page fitted to its blocks (after `--paper`);
- the parameters and uncertainty flags, as `export` takes them.

## In the viewer

**View › Report** (or `ui.report`) opens the report as a tab beside the thermal image's: **Thermal image** and **Report** over the picture. The Report tab is closed by its × (or a middle click, `ui.closeReport`), which leaves the thermal image's tab alone; the Thermal image tab's × closes the file, its report with it (`file.close`). The report's tab stays open from file to file, showing each one's page. Showing it stops a drawing begun on the picture (its keys are the page's then) and shows the inspector if it was hidden, as the report's settings are there. The mouse wheel (or a pinch) over the Report tab zooms the page about the pointer, from fitting the tab up to eight times that; scrolling sideways, a drag beside the page or one with the middle button moves it, and Fit, Zoom in, Zoom out and 1:1 (the paper as large as it is, within that range) zoom the page while its tab shows, as do their keys (F, +, −, 1); one asked for while a block is moved or drawn waits until it is let go. The Report tab shows the page as it will be saved, and the inspector beside it holds the report's cards, before the image's (the palette, range and parameters change the page too):
- **Report**: *Save report…* (PDF, preselected, PNG or JPEG; in a browser, a download); the paper: A4, US Letter or Custom (its width and height, set when let go), *Fit to blocks*, portrait or landscape, the resolution and the page's text size;
- **Blocks**: *Add a block…*, and the blocks, to choose one;
- the chosen block (*Thermal image block*, …): its place and size in millimetres, a title's or text's text, whether the thermal image names its measurements, the measurement a profile or histogram shows, its text size; *To front*, *Remove*. Chosen on the page, its card scrolls into view;
- **Layout**: *Reset* to the default layout, *Make default*, *Built-in default*, *Use template…* and *Save template…* (in a browser, the page's picker and a download);
- **Notes on the report**, set as typed.

While the Report tab shows, the tool pane on the left holds the page's blocks instead of the picture's tools: **Select** (a click on the page chooses a block), then the blocks in five slots: the title, text and notes; the thermal image, photo, overlay and colour bar; the measurements, differences and formulas; the profile and histogram; the parameters and the source. Each block is a tool, like the Box tool on the picture: a click on its slot chooses it (the slot shows pressed), and it stays chosen until **Select** or Esc. Each slot shows the kind of its group last chosen or added (from the pane or *Add a block…*); a right click, a click on its corner mark, or holding it opens the others, and choosing one there chooses it as the tool. With a block tool, the pointer over the page is a crosshair: a drag draws the block from where it was pressed to where it is let go, on the page's 0.5 mm grid and kept on the page (a side drawn shorter than 5 mm is made 5 mm); a click, or a drag smaller than 5 mm both ways, places it at its usual size with its top left corner there. The block added is chosen, its card shown. A drag over a block draws too: under a block tool the blocks aren't chosen or moved (Select does that). Esc while drawing lets go of the block, nothing added (another file or analysis shown meanwhile does too); Esc otherwise goes back to Select, and a further Esc lets go of the block chosen. *Add a block…* in the Blocks card still adds one in the middle of the page. A tool's letter (S, B, L, …) shows the thermal image again with that tool, unless a block is being drawn, moved or resized (then it waits).

On the page, a click chooses a block, dragging it moves it and dragging its corner's handle resizes it, in steps of 0.5 mm and kept on the page. The arrow keys move the chosen block 1 mm (10 mm with Shift; with no block chosen they go through the folder, as on the thermal image), Delete or Backspace removes it, and Esc lets it go. Choosing a measuring tool (Line, Polyline, Polygon, the magic wand) shows the thermal image again, to draw on. Each change, typing included, is one of the commands above as it is made, so nothing waits in the pane: it is kept with the analysis at once, and undone as the analysis's other changes are (by reverting it). The page shown is drawn again whenever what it shows changes, however that happened.

## Drawing

The blocks draw through one interface in millimetres (`report::draw::Surface`): rectangles, lines, ellipses, dots, pictures and text, each glyph placed from the bundled fonts' metrics (`report::draw::place`). The PNG, the JPEG and the viewer's preview come from its pixel implementation (`report::raster`), the PDF from its vector one (`report::pdf`); both place every glyph where `place` says, so the PDF lays out exactly as the picture does.

## PDF

A report saved as `.pdf` is one page of the paper's size. The layout's `dpi` doesn't change it, though a layout is still checked to be one that can be saved as a picture at its `dpi` (for very large paper, set fewer):
- **Text** is text, in the same fonts, embedded as subsets of the glyphs the page uses, each glyph mapped back to its character, so the text can be searched and copied. Text a block cuts off is cut from the file too: a character none of whose outline lies inside its block is left out, one cut through is kept whole, and a space is kept between characters kept (or where its width, from the font's ascent to its descent, lies inside). Blocks drawn over others hide them only on the page: text under a later block stays in the file, searchable and copyable, so covering text is no way to remove it (remove the block, or change its text). Lines, outlines, the colour bar's frame, plots and histograms are vectors, sharp at any zoom.
- **Pictures** (the thermal image, the photo, the overlay) are embedded losslessly (zlib), at their own resolution: the photo as the file stores it, a thermal image with one value a pixel. A picture with transparent parts carries its alpha along.
- **A thermal image's pixels stay squares.** PDF readers often smooth a small picture they enlarge, which would blend measured pixels into values nobody measured. So a picture drawn sharp is marked not to be smoothed, and along a side where it has fewer than 150 pixels an inch as drawn, its pixels are repeated to 300 (at most 16 times, and to 16 million pixels in all). A picture is embedded once for each way it is drawn: a template showing the thermal image twice, small and large, embeds it as it is and repeated. A thermal image is so repeated; a photo-sized overlay is fine enough as it is. The photo is smoothed, as on the picture.
- **Reproducible:** the same page gives the same bytes. The PDF's metadata holds no date and no path, only the file's name in its title and planck's version as its producer (the page itself shows what its blocks show, such as the capture date in the title); its identifier is a hash of the title, the page's size, the fonts, the pictures and the drawing.

The MCP `report` tool returns the page as an image, for an agent to look at; a PDF is saved with `export.report` and a `.pdf` path in the write root.

## Fonts

Text is drawn from the outlines of the fonts egui ships, through the `epaint_default_fonts` crate:
- Ubuntu Light (Ubuntu Font Licence 1.0);
- for characters Ubuntu Light lacks, Hack (MIT, with Bitstream Vera parts).

A PDF embeds the subsets it uses; both licences allow fonts to be embedded in documents. The fonts are not stored in this repository. Characters neither font has, such as Chinese, Japanese or Korean, show as an empty box.
