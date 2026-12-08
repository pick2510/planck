# Report page

A **report page** is one picture of the open thermogram, laid out on A4 or US Letter paper at 300 dpi. It shows any of:

- the thermal image with its measurements;
- the photo;
- the colour bar;
- the measurements' table;
- differences and formulas;
- a profile and a histogram;
- the parameters and the provenance;
- notes and free text.

Each of these is a **block** placed and sized freely on the page.

The engine draws the page in software, with the same code everywhere, so `planck-cli report`, the MCP server's `report` tool and, once its page editor comes, the viewer give the same pixels. A page takes well under a second.

The page is drawn from what is open: the readings, the parameters as set, the view's palette, range, colours, transparency and isotherm, the unit shown, and the analysis's notes. It is therefore reproducible: the same thermogram (under the same file name) with the same saved analysis, and no changes made since it was saved, shown in the same unit (°C, °F or K) and with the same parameter uncertainties assumed, gives the same page. The analysis keeps neither the unit nor the uncertainties: the unit is a preference of the viewer's, and the uncertainties are set for the session. The provenance block also says where the analysis is kept and which planck drew the page, so a page from another place or another planck version differs there.

## Paper

| Paper | Size (mm) | Pixels, portrait |
|---|---|---|
| `a4` | 210 × 297 | 2480 × 3508 |
| `letter` | 215.9 × 279.4 | 2550 × 3300 |

`landscape` swaps width and height.

## Layout

A layout is JSON. The saved analysis keeps it as `report` (see `docs/analysis.md`), and a template file keeps it to use again:

```json
{
  "paper": "a4",
  "orientation": "portrait",
  "blocks": [
    { "kind": "title", "at": [15, 15, 180, 12] },
    { "kind": "thermal", "at": [15, 30, 88, 66], "labels": true },
    { "kind": "histogram", "at": [107, 30, 88, 66], "measurement": "Socket" },
    { "kind": "text", "at": [15, 100, 180, 20], "text": "Seen from the street, 8 a.m." }
  ]
}
```

- **`paper`:** `a4` (the default) or `letter`.
- **`orientation`:** `portrait` (the default) or `landscape`.
- **`blocks`:** at most 100, drawn in order. A later block is drawn over an earlier one where they overlap.
  - **`kind`:** one of the kinds below.
  - **`at`:** `[x, y, width, height]` in millimetres from the page's top-left corner. Width and height are more than 0, and the block lies on the page (up to 0.05 mm over its edge is taken as rounding).

  Nothing a block draws reaches outside its rectangle.

| Kind | Shows | Options |
|---|---|---|
| `title` | The file's name, or `text` with the name below it; the date taken and the camera | `text` |
| `thermal` | The thermal image with the view's palette, range, colours, transparency (a light chequer shows through) and isotherm, and with the measurements' local parameters. Each thermal pixel is a sharp square, never smoothed: what is shown is what was measured. The measurements are outlined in black under white, with their names on white tags unless `labels` is `false` | `labels` |
| `photo` | The visible photo, or a line saying the file holds none | |
| `colourBar` | The colour scale over the range, as the image's colours are given (steps, transparency, isotherm), with ticks in the unit shown and the alarms' limits in red. Horizontal when the block is wider than high, else vertical, hottest at the top | |
| `measurements` | A table of each measurement's name, kind, minimum, maximum and mean in the unit shown (± the standard uncertainty when uncertainties are given, "± ?" where it could not be worked out; a spot has its one temperature as the mean), its size on the object when any measurement has one, and, when there are alarms, the ones it crosses (▲), else those undecided (?: the limit lies within the reading's expanded uncertainty, twice its standard uncertainty, or that uncertainty is unknown), else "not checked" (no alarm checks it), "clear" (every alarm that checks it is) or "no reading" (an alarm had no temperature to check) | |
| `differences` | Each difference, in K (°F for Fahrenheit) | |
| `formulas` | Each formula's name, value and text | |
| `profile` | The temperatures along a line or polyline, against the distance in pixels | `measurement`: its place (from 0) or name (case ignored; refused when two have it); by default the first line or polyline |
| `histogram` | How the temperatures are spread, in 32 bins | `measurement`: by default the whole image |
| `parameters` | Each measurement parameter and where it comes from: the file's, or set here with the file's value. Also each measurement's own parameters, the emissivity image (its file, how many pixels it gives and their range), the emissivity mask, and the size's field of view and distance | |
| `provenance` | The file's name and format, the SHA-256 of the file as it was read when opened, the thermal image's size, the camera (with its serial number), when it was taken, its GPS position, the palette and range, where the analysis is kept (in a project, the file it was applied from or saved to, beside the file, not saved, or none; with "changes not saved" when there are) and planck's version | |
| `notes` | The analysis's notes | |
| `text` | Free text | `text` (required) |

- **What does not fit is cut, and says so.** A table, list or text that does not fit its block ends with a line such as "… 3 more measurements (see the measurements export)". In a block too low for even that line under its heading, the line takes the block's last line instead; a block lower than a line of text (about 3 mm) shows only part of it. A profile too long to sample whole (more than 100,000 samples along it) shows its start, and its heading says so. A name too wide for its column ends with "…".
- **When there is nothing to show, the block says so.** For example, a profile or histogram whose `measurement` is not there says `no measurement "…"`, and one that two measurements share says which name can't be told apart.
- **Text:** the blocks' texts together may be up to 10,000 characters. Line breaks are kept, and lines wrap at spaces. A `measurement` name has at most 64 characters, as a measurement's own.

### The built-in layout

A file whose analysis has no `report` uses the built-in layout. Upright, top to bottom:
1. the title;
2. the thermal image and the photo side by side;
3. the colour bar;
4. the measurements' table;
5. the differences and the formulas side by side;
6. a profile and a histogram side by side;
7. the parameters and the provenance side by side;
8. the notes.

Landscape, the title runs across the top, with two columns below it:
- **left:** the images, the colour bar, the measurements' table, the differences and formulas, and the notes;
- **right:** the profile, the histogram, the parameters and the provenance.

The margins are 15 mm. It is laid out for each paper and either way up: `report.paper` with no layout of the analysis's own gives the built-in layout for that paper.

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
| `report.set` | `layout`: a layout, or `null` for the built-in one |
| `report.paper` | `paper` (`a4`, `letter`) and `orientation` (`portrait`, `landscape`; by default as it is). Blocks laid out by hand are scaled to the new page, each kept on it and at least 0.1 mm wide and high. The built-in layout becomes the built-in layout for that paper |
| `report.loadTemplate` | `path`: a template's layout for the open file |
| `report.saveTemplate` | `path`: the open file's layout as a template |
| `export.report` | `path`: the page as `.png`, `.jpg` or `.jpeg`. Never over the open thermogram, a saved analysis or a camera's file |

### `planck-cli report`

`planck-cli report FILE -o page.png` saves the page. It takes the layout from the analysis, or from `--template T.planck-report.json`. It takes these flags:
- `--paper a4|letter`;
- `--landscape`;
- `--notes TEXT`;
- the parameters and uncertainty flags, as `export` takes them.

## Fonts

Text is drawn from the outlines of the fonts egui ships, through the `epaint_default_fonts` crate:
- Ubuntu Light (Ubuntu Font Licence 1.0);
- for characters Ubuntu Light lacks, Hack (MIT, with Bitstream Vera parts).

The fonts are not stored in this repository. Characters neither font has, such as Chinese, Japanese or Korean, show as an empty box.
