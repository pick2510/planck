# Measurements: which pixels each one reads

Every measurement reads some of the thermogram's pixels and reports their temperatures. A spot shows its one
temperature. Every other shape shows:

- **minimum** and **maximum**: the lowest and highest temperature among the pixels it reads;
- **mean**: the arithmetic mean of those temperatures, summed in double precision;
- **median**, **5th** and **95th percentile**: with the n temperatures sorted and counted from 0, the value at
  rank (n − 1)·p for p = 0.5, 0.05 and 0.95, interpolated linearly between the two temperatures around it where the
  rank falls between them (as `PERCENTILE.INC` in a spreadsheet, and NumPy's default). Four pixels at 10, 20, 30 and
  40 °C have the median 25 °C, the 5th percentile 11.5 °C and the 95th 38.5 °C;
- **standard deviation** (kelvin) and **variance** (its square, K²): the root of the mean squared deviation from
  the mean, divided by n, not n − 1. A region's pixels are all the pixels there are, not a sample drawn from them.
  The deviations are summed in double precision, around the mean already found.

A pixel without a temperature (outside the camera's range, or made so by the parameters) is left out of all of
them. A shape whose pixels have no temperature at all shows none. For a spot, the median and percentiles are its
temperature and the spread is 0. Uncertainties, where given, are propagated to the minimum, maximum and mean only.

A **histogram** counts the same temperatures (a line's samples, a pixel sampled twice counted twice) in equal bins
from the lowest to the highest of them: 32 unless asked otherwise (1 to 1000). Bin i holds the temperatures from its
lower edge up to, but not including, the next one; the last also holds the highest. Where all of them are the same
there is one bin. The image's histogram counts every pixel with a temperature. The inspector's **Histogram** card
shows the selected measurement's (the image's when none, or a spot, is selected; hover a bar for its range and
count); `planck-cli inspect --histogram[=BINS]` prints them, and the measurements export's JSON holds each
measurement's (`crates/thermogram/src/histogram.rs`).

A **temperature difference** takes one measurement's maximum, minimum, mean or median less another's (or less
another of its own, as a region's maximum less its minimum), in kelvin (the viewer shows it as a span in the unit
chosen, so ×1.8 in °F); a spot's is its one temperature, whichever is asked. It has no value where either side has no temperature. Removing a measurement removes the differences it is a side of; the others keep
their measurements. In the viewer: **+ Difference** in the Measurements card (or Measure › **Difference**) adds one
from the selected measurement (else the first) to the first other one, maximum to maximum (a single measurement's
maximum less its minimum), then each side is picked below it, and its ✕ removes it. Commands `measure.addDifference`,
`measure.setDifference` and `measure.removeDifference`; `planck-cli inspect --difference "A [STAT] - B [STAT]"`;
there each side is a measurement's name, optionally followed by its statistic, and one that can be read two ways (a
name holding " - " or ending in a statistic's word) is refused. The saved analysis keeps them and the measurements
export's JSON holds them (CSV does not); copying measurements to another image leaves them behind
(`crates/thermogram/src/difference.rs`).

A **formula** is a named number computed from the measurements' statistics and sizes, the file's parameters and
the formulas above it: a thermal index `(Sp1 - reflected) / (Bx1.max - reflected)`, the mean of several spots
`avg(Sp1, Sp2, Sp3)`, a spread in per cent `100 * (Bx1.max - Bx1.min) / Bx1.mean`, an area in square metres
`Bx1.area`. See [Formulas](#formulas)
below.

Coordinates are thermal pixels, with (0, 0) at the top-left corner of the first pixel. Pixel (i, j) covers
[i, i + 1) × [j, j + 1), and its centre is at (i + 0.5, j + 0.5). The rules below are implemented in
`crates/thermogram/src/measure.rs` (`Measurement::for_each_pixel`), and the tests in
`crates/thermogram/tests/it/shapes.rs` check them.

## Spot `X,Y`

The one pixel under the point: (⌊X⌋, ⌊Y⌋).

## Box `X,Y,W,H`

The pixels from column ⌊X⌋ up to, but not including, ⌊X + W⌋, and from row ⌊Y⌋ up to, but not including,
⌊Y + H⌋. These bounds are clamped to the image first. A box drawn in planck lies on whole pixels, so it reads exactly
the pixels it covers. A box that a camera stores backwards (a negative width or height) is read as the same box the
right way round.

## Ellipse `X1,Y1` to `X2,Y2`

An ellipse is given by two opposite corners of the box around it:

- its centre is the middle of that box;
- its half-axes are half the box's width and height, at least half a pixel each.

It reads every pixel whose **centre** lies inside the ellipse or on its outline. A pixel the outline only cuts
through, with its centre outside, is not read. This is the rule for the camera's ellipses and for those drawn in
planck alike.

## Polygon `X,Y;X,Y;X,Y…`

A closed region through three or more corners, at most 20 000 (one drawn by clicking, at most 1000). The last
corner joins the first. It reads every
pixel whose **centre** lies inside it, by the **even-odd rule**:

- A pixel is inside when a ray from its centre to the right crosses the polygon's edges an odd number of times.
- A polygon that crosses itself, like a figure eight, reads both loops. Where two loops overlap, the pixels are
  outside.
- A centre exactly on an edge is inside when the region lies to that edge's right, and outside when it lies to its
  left. On a horizontal edge, it is inside when the region lies below the edge (a top edge), and outside when it lies
  above (a bottom edge). So two polygons that share an edge never read the same pixel, and together they read
  exactly what one polygon around both reads.
- A polygon with no area (all its corners on one line) reads nothing.

A polygon whose corners lie on pixel edges and whose sides are horizontal or vertical reads exactly what the box
with those edges reads.

## Regions found by temperature: the magic wand and hot and cold spots

Both find a **region**: pixels connected by their sides (not only by a corner), and add it as a polygon that reads
exactly those pixels.

- **Magic wand** (`measure.wand`; the pane's **Magic wand** tool, then click the image): the pixels connected to the
  clicked one whose temperature lies within the **tolerance** of its own, both ends included (default ±2 K). Pixels
  inside the region that are warmer or colder are left out, as holes.
- **Hot and cold spots** (`measure.spots`, Measure › **Hot spots** or **Cold spots**): the regions of pixels at or
  above (at or below) a **threshold**, of at least a **minimum** number of pixels (default 4), the hottest
  (coldest) first by the hottest (coldest) pixel in each, at most a **count** (default 3, at most 20). They are
  named `Hot1`, `Hot2`, … and `Cold1`, …. Without a threshold, it is the image's 95th percentile (5th for cold
  spots): the lowest temperature that at least 95 % of the pixels do not exceed (nearest rank). Unlike a region's
  percentiles (above), it is not interpolated: it is a temperature some pixel has, so that pixel counts as at or
  above it.

The polygon runs along the pixels' edges and turns only at their corners. Holes, and parts that touch only at a
corner, are joined to the outline by a line out and back along the same path: the even-odd rule counts it twice,
so it changes nothing. A region whose outline would need more than 20 000 corners is refused (another tolerance or
pixel may give a simpler one); a hot or cold spot left out for that is named in the status. Regions are found
only on images at most 16 777 216 (2²⁴) pixels wide and high, where every corner is exact. Once added, the polygon
is like any other: moved, edited and saved as one. Dragging a corner moves every pass of the outline through that
place together, so the lines out to holes and back stay matched.

## Line and polyline

A line or polyline is a profile: it reads the temperature at points along it, not a region. It takes:

- one sample at the first point;
- then, along each segment, one sample per pixel step: as many samples as the larger of the segment's horizontal
  and vertical extent.

Each sample reads the pixel under it. Every column or row that a segment spans gets a sample. A pixel whose corner
a diagonal only clips may get none, and a pixel may be sampled more than once, where segments meet or along a
steep segment. All the statistics are taken over the samples, so such a pixel counts once for each
sample. A profile has at most 100 000 samples.

## Local parameters

A measurement can be read with a local emissivity, reflected temperature and distance instead of the image's, for an
object unlike the rest of the scene, for example a shiny pipe on a painted wall (`measure.setParameters`, or Local
parameters in the Parameters card). Its pixels' temperatures are then recomputed from the raw values with the
image's parameters, but with each one it gives in their place; those it leaves out follow the image's, also when
they change later. Everything about the measurement uses them: its reading and percentiles, its histogram, a line's
profile, the uncertainties propagated, its differences, the formulas that name it, its copied readings, and the
statistics saved. Only radiometric files can do this. A distance acts only in a file with an atmosphere model:
without one, a measurement whose only local parameter is a distance reads as one without local parameters.
`measure.clearParameters`, or `null` for one of them, goes back to the image's.

The picture reads them too. Each pixel inside a measurement with local parameters is read with those, so the picture
shows the pipe with its own emissivity. Where several such measurements cover a pixel, the one listed last (added
last) is taken. The picture's temperatures are used throughout:

- what is shown, and the colour scale's range while it follows the image (Fit to image included);
- the temperature under the pointer and its uncertainty, a copied temperature, MCP `temperature_at` and
  `planck-cli at`;
- the Image card's minimum, maximum and mean, the hottest and coldest pixel, the whole image's histogram, hot and
  cold spots and the magic wand;
- the temperatures saved (`export.temperatures`), a comparison with a reference, and the uncertainty map (each
  pixel's uncertainty propagated with the parameters it is read with);
- every measurement without local parameters: a wall box drawn around the pipe reads the pipe's pixels as the pipe's.
  Its uncertainties come from each pixel's parameters.

A measurement with local parameters that act reads with its own throughout its shape, also where a later one covers
part of it. While no measurement has local parameters that act, and the mask has no regions, the picture is the image.

## Emissivity mask

The emissivity mask holds regions of the image read with their own parameters: an emissivity, and a reflected
temperature or distance where given (as a measurement's local parameters; at least one that acts). They give no
readings of their own; they make the picture, as measurements' local parameters do, so the picture, its colour scale,
the pointer and every measurement without local parameters read them. A region is a box, an ellipse or a polygon on
the image (a magic wand's region is a polygon). Only radiometric files can have a mask. At most 100 regions.

Where both cover a pixel, a measurement's local parameters win over the mask: the mask lies under the measurements,
whatever the order they were added in. Where mask regions overlap, the one listed last is taken. A measurement with
local parameters reads with its own throughout its shape, as above; the image's parameters fill in those it leaves
out, not the mask's.

- `mask.add` adds regions: each a `shape` (as `measure.add` takes one), a `name` (`M1`, `M2`, … when left out;
  unique among the mask's regions, ignoring case) and its `parameters`.
- `mask.fromMeasurement` makes a measurement a region: its shape and name, its local parameters with those given over
  them (without any, the image's emissivity, to be changed). The measurement goes, with what goes with it as
  `measure.remove` says, unless `keep` is true.
- `mask.set` changes a region's name (`to`), shape or parameters (`null` for one follows the image's again);
  `mask.remove` removes it.

In the viewer, the Parameters card's Emissivity mask section lists the regions, each with its emissivity to type and
✕ to remove it, and makes the selected box, ellipse or polygon a region. The image shows each region's outline
dashed, with its name and emissivity. Readings tell where the mask reads part of them: their provenance names the
regions ("… where the mask's region Glass covers it"; `partlyMasked` in the measurements export's JSON,
`partly_masked` in MCP and `planck-cli inspect --json`), the status bar names the region under the pointer ("· mask
Glass"), and MCP `temperature_at` and `planck-cli at` give it as `mask`. MCP `inspect` and `planck-cli inspect` list
the regions. The mask is saved with the analysis (`docs/analysis.md`).

### Emissivity image

For a scene of many surfaces, an emissivity image gives each pixel an emissivity of its own: a file of the image's
size, imported for the open file (`mask.importEmissivity`, a path; in the viewer, Import emissivity image… in the
Emissivity mask section, which in a browser shows the page's picker for one file). It is read from a single-band
TIFF (floating-point samples are the emissivity; 8- and 16-bit integer samples a fraction of their largest value),
an 8- or 16-bit grayscale PNG (a fraction, as for TIFF), or a CSV file (one image row per line, read as `planck-cli
compare` reads temperatures). `docs/formats.md` ("Emissivity image") has the details. A pixel without one (`NaN`, an
empty field, or 0) is read with the image's emissivity; any other value must be from 0.01 to 1, as a local
emissivity, and an image with a value outside that, of another size (told before its pixels are decoded), or giving
no pixel one, is refused, saying why. The import says how many pixels it gives one and their range, and how many of
those have no temperature with their emissivity, if any (too little of the object's radiation reaching the camera).
Only radiometric files can have one; importing another replaces it, and `mask.removeEmissivity` removes it.

Each pixel it gives one is read with that emissivity and the image's other parameters. It lies under the mask: a
mask region wins over it, and a measurement's local parameters over both. Like the mask's regions it gives no
readings of its own; the picture, its colour scale, the pointer and every measurement without local parameters read
it. No uncertainties are propagated for the pixels it reads (each has its own emissivity), so with uncertainties
given, a reading over it has none where those pixels count.

The Emissivity mask section shows the file it came from, how many pixels it gives one and their range, with ✕ to
remove it. Provenance tells where it reads part of a measurement ("… where the emissivity image gives a pixel's
emissivity"; `partlyEmissivityImage` in the measurements export's JSON, `partly_emissivity_image` in MCP and
`planck-cli inspect --json`); the status bar gives a pixel's emissivity from it ("· emissivity image 0.850"), as MCP
`temperature_at` and `planck-cli at` do (`emissivity_image`). MCP `inspect` and `planck-cli inspect` describe it. The
analysis saves it whole, so it reopens without the file it came from (`docs/analysis.md`). As a saved analysis may
hold at most 16 MiB, an image of many distinct values (about 5 bytes a pixel once packed; an image of a few surfaces
packs far smaller) can be too large to save from about 3 million pixels on: saving then says so.

### Where a reading's parameters come from

Each measurement tells the parameters its reading is worked out with, and where each comes from:

- **the file's:** as the file stores it;
- **changed:** the image's, changed from the file's (by hand, a command or a saved analysis), with the file's value;
- **local:** the measurement's local parameter.

A measurement without local parameters also names the measurements whose local parameters part of it is read with
(those covering some of its pixels in the picture). The viewer shows what isn't the file's when the pointer rests on
a reading in the Measurements card ("Read with the file's parameters, except …"). With the pointer on the image, the
status bar names the measurement whose local parameters the pixel under it is read with ("· local parameters of
Pipe"); MCP `temperature_at` and `planck-cli at` (`local_parameters_of` in `--json`) tell the same. The
measurements export's JSON has it as `readWith`, MCP `inspect` as `read_with`, and `planck-cli inspect` as
`read_with` in `--json` (in its text, a line under each measurement where any parameter isn't the file's or part of
it is read with another's local parameters). The parameters listed are those `params.set` takes (the window's
temperature, which acts below a transmission of 1, isn't among them). A file of finished temperatures has no
parameters to tell.

## Placing

- A shape added by a command (`measure.add`, `planck-cli inspect --spot/--box/--ellipse/--polygon/--line/--polyline`,
  a paste) must lie on the image:
  - every point of a spot, line or polyline lies on it;
  - a box, an ellipse's box, or every corner of a polygon lies on it, the far edges included.
- A box must also cover a whole pixel, and an ellipse or polygon must hold at least one pixel's centre. A shape that
  reads nothing is refused rather than shown empty.
- A camera's own shapes are read as stored, even where they reach past the image: they read the pixels that lie on
  it.
- An ellipse or polygon dragged (whole, or by a corner) so that it holds no pixel's centre (a polygon's corners on
  one line, a tiny ellipse between pixel centres) is not taken: it stays where it was, and the status bar says why.
  A camera's ellipse exactly as the file holds it is always taken.

## Drawing them in the viewer

The tool pane on the left holds the tools (View › Window › **Tools** shows or hides it). A tool stays chosen until
another is, or Esc goes back to **Select**. It stays across files, but goes back to Select where it can't be used, for
example when the visible photo is shown, and a measurement tool waits while a folder search looks for the next file. A slot with a mark in its corner holds a group: it shows the tool last chosen
of it, and a right click, a click on the mark, or holding it opens the others. Over the picture a measurement tool's
cursor is drawn by planck: a crosshair open at its point, with the tool's sign beside it. The cursor is dark over
light colours and light over dark ones.

| Tool (key) | On the image |
|---|---|
| **Select** (A) | a click selects; a drag moves or resizes what is under it, or else pans; Shift+drag draws a box and Ctrl+Shift+drag (Cmd+Shift+drag on a Mac) an ellipse; a double-click adds a spot |
| **Hand** (H, or Space held) | a drag pans, over a measurement too |
| **Zoom** (Z) | a click zooms in about it, Alt+click out; a dragged rectangle is zoomed to |

| Shape | Add | Change (with Select) |
|---|---|---|
| Spot | the **Spot** tool (S): click | drag it |
| Box | the **Box** tool (B): drag, even over a measurement | drag its border or label to move it; drag a corner to resize it |
| Ellipse | the **Ellipse** tool (E): drag | drag its outline or label to move it; drag a corner of its box to resize it |
| Polygon | the **Polygon** tool (G): click its corners. Clicking the first corner again (the cursor shows it filled), a double-click, or Enter closes it; Backspace takes back a corner, Esc lets it go | drag a corner to move it; drag an edge or the label to move the whole polygon |
| Line, polyline | the **Line** (L) or **Polyline** (P) tool: click its points (a polyline's end: a double-click or Enter) | drag a point, or drag along it |
| Region | the **Magic wand** tool (W): click the image (each click adds one, a double-click's second none). Its tolerance is the field in Measure › Find. While the folder is searched for the next or previous file it waits. Or Measure › **Hot spots** / **Cold spots** | as a polygon |

Spot, box and ellipse also come from the engine's commands
(`measure.addSpot`, `measure.addBox`, `measure.addEllipse`; the Measurements card's **+ Spot**, **+ Box** and
**+ Ellipse**), which add them in the middle of the view.

Boxes and ellipses drawn or resized by hand snap to whole pixels, their size shown beside the pointer meanwhile. Polygon corners and line points stay where they
are clicked.

## Formulas

A formula's value is computed each time the readings or sizes change, with **temperatures in the unit shown**: the
viewer's unit (Home › Colours), `planck-cli inspect --unit c|f|k` (default `c`), and in the measurements export
the viewer's unit, named in `unit.formula`. So `Bx1 / Sp1` differs between °C and K, while `Bx1 - Sp1` is a span
(×1.8 in °F). The value has no unit of its own.

What a formula reads:

- **a measurement's statistic**, `NAME.STAT` or `m[i].STAT` (`i` its place in the list, from 0):
  - `max`, `min`, `mean`, `median`, `p5`, `p95`: temperatures, as above;
  - `std`: the standard deviation, a span (×1.8 in °F); `var`: the variance, a span squared (×3.24 in °F);
  - `pixels`: how many temperatures were read;
  - `length`: a line's or polyline's length on the object, in metres; `area`: a region's area on the object (a box,
    ellipse or polygon), in square metres. Both come from its [size](#size), whatever the unit shown, and have no
    value without one (no field of view or distance) or for another shape (a spot has neither). A measurement with
    its own distance is sized at that distance. They need no temperature;
  - `surfaceRh`: the inside air's relative humidity (%) at the measurement's coldest pixel, the highest it reaches
    there, with the inside climate ([building physics](building.md)); no value without one, or where that pixel is
    outside −40 to 50 °C (the formula's range);
  - `frsi`: the temperature factor at the measurement's coldest pixel (its lowest), with the inside and outside air
    temperatures ([building physics](building.md)); no value without the outside temperature;
  - `atRisk`: the share (%) of the temperatures it reads that are at or below the critical surface temperature, at
    risk of mould or condensation ([building physics](building.md)); no value without the inside climate;
  - a measurement without `.STAT` is its `max` (a spot's every temperature statistic is its one temperature).
- **a parameter of the file**: `emissivity`, `distance` (m), `reflected`, `air` and `windowTemperature`
  (temperatures, as above), `humidity` (%), `window` (the window's transmission, 0 to 1). A file of temperatures
  has none. These are the image's, also in a formula about a measurement with local parameters (its readings are
  read with those).
- **the inside climate**, given by hand ([building physics](building.md)): `insideAir` (a temperature, as above),
  `insideHumidity` (%), `dewPoint` (a temperature) and `outsideAir` (the outside air's temperature, given with it).
  No value without one; any file can have one.
- **a formula above it**, by its name or `f[i]` (from 0). A formula cannot use itself or one below it, so there are
  no cycles.
- **functions**: `abs(x)`, `sqrt(x)`, `pow(x, y)`, and `min`, `max` and `avg` of 1 to 100 values.

The grammar (EBNF):

```ebnf
formula     = sum ;
sum         = product , { ( "+" | "-" ) , product } ;          (* left to right *)
product     = unary , { ( "*" | "/" ) , unary } ;              (* left to right *)
unary       = "-" , unary | power ;                            (* -2^2 = -(2^2) = -4 *)
power       = primary , [ "^" , unary ] ;                      (* right to left: 2^3^2 = 2^9; 2^-1 is 0.5 *)
primary     = number
            | "(" , sum , ")"
            | function , "(" , sum , { "," , sum } , ")"
            | reference ;
reference   = measurement , [ "." , statistic ]
            | formulaRef
            | name , [ "." , statistic ] ;                     (* a measurement, a formula or a parameter *)
measurement = ( "m" | "M" ) , "[" , index , "]" ;
formulaRef  = ( "f" | "F" ) , "[" , index , "]" ;
name        = identifier | quoted ;
identifier  = ( letter | "_" ) , { letter | digit | "_" } ;    (* letter: any Unicode letter; digit: 0-9 *)
quoted      = '"' , { character - '"' | '""' } , '"' ;          (* "" stands for one " *)
statistic   = "max" | "min" | "mean" | "median" | "p5" | "p95" | "std" | "var" | "pixels" | "length" | "area"
            | "surfaceRh" | "frsi" | "atRisk" ;
function    = "abs" | "sqrt" | "pow" | "min" | "max" | "avg" ;
number      = digits , [ "." , [ digits ] ] , [ exponent ]
            | "." , digits , [ exponent ] ;
exponent    = ( "e" | "E" ) , [ "+" | "-" ] , digits ;
index       = digits ;                                         (* from 0 *)
digits      = digit , { digit } ;
```

Rules that the grammar does not express:

- Whitespace (spaces, tabs, any Unicode space) may stand between any two tokens. Statistics, functions, parameters and names are matched ignoring case.
- An identifier followed by `(` is a function; any other is a name. So a measurement named `max` is `max`, and the
  function is `max(…)`. `abs` and `sqrt` take one value, `pow` two.
- A `.STAT` follows only a measurement.
- A bare name that is a parameter's is the parameter. In quotes, a name is never a parameter: a measurement named
  `air` is `"air"`. Any other name, bare or quoted, is the one measurement or formula above with that name; a name
  that two of them share is refused (write `m[i]` or `f[i]`), as is one that none has. A name that is not an
  identifier (`Box 1`, `Pipe - in`) is written in quotes.
- The parameters' names are those above: the file's and the inside climate's. A new formula can't be named as a
  parameter. A saved formula refers to measurements, formulas and parameters by place, so it reads back whatever they
  are named. One saved with `insideAir`, `insideHumidity` or `dewPoint` as its name (by planck 0.2 or earlier), or
  with `outsideAir` (by planck 0.3 or earlier), before these were parameters, keeps it, and other formulas show it
  in quotes (`"dewPoint"`), as typed text must too;
  saved with an older parameter's name (`air`), it is refused, as it always was.
  A *measurement* so named is likewise written in quotes: bare, the name is the parameter.
- At most 1000 tokens (numbers, names, operators, brackets, commas: a count that is the same however the formula is
  shown or saved), nested at most 64 deep (brackets, function calls, signs, powers), and at most 500 formulas.
- A formula has **no value** where something it reads has none: a measurement without a temperature (or, for
  `length` and `area`, without a size of that kind), a parameter
  the file does not have, a formula above without a value, a division by zero, the root of a negative number, or a result
  too large for a number. It is computed in double precision.

A formula is kept with its references resolved. It is shown with the names as they are now: renaming a measurement
renames it in every formula. A name that would read as something else (renamed to a parameter's name, or to another
measurement's) is shown in quotes or as `m[i]` / `f[i]`, so the text shown always reads back as the same formula. So
is a label longer than a typed name may be (64 characters, one read from a file), which keeps the text shown within
what a formula may hold. A formula's own name is checked as a measurement's, must not be a parameter's, another
formula's or a measurement's (ignoring case), and is `F1`, `F2`, … when not given. A measurement added or renamed
later may still take a formula's name: both are then shown by place, and a formula using either writes `m[i]` or
`f[i]`. Removing a measurement or a formula removes the formulas that use it, and those that use them; the others
keep what they use. A saved analysis keeps each formula's text by place (`m[i]`, `f[i]`), which outlasts renames, and
a formula that would make it too large to save (over 16 MiB with the measurements) is refused; an edit that makes
one no longer is always taken. Copying measurements to another image leaves them behind.

In the viewer: **+ Formula** in the Measurements card (or Measure › **Formula**) adds one of the selected
measurement (else the first). Below its name and value is its text: type into either, and Enter or a click
elsewhere applies it. Esc puts it back. A formula that is refused stays as typed, in red, and the status bar
says why. Its ✕ removes it. Commands `measure.addFormula` (`formula`, `name`), `measure.setFormula` (`index`,
`of`, `name`, `formula`) and `measure.removeFormula` (`index`, `of`). `of`, the formula's name now, is optional: given,
the call is refused unless the formula at `index` has that name (ignoring case and spaces around it), so one repeated after the list changed (a removal
moves those below up) cannot reach another; the viewer always gives it. `planck-cli inspect --formula "[NAME=]EXPR"`
(repeatable; the name is what comes before the first `=` outside double quotes; `--unit` for the unit), whose text
output says the unit in a `formulas: temperatures in …` line and whose `--json` has `formulas` (`name`, `formula`, `value`) and
`formula_unit` (`crates/thermogram/src/formula.rs`).

## Alarms

An **alarm threshold** is a named limit that measurements are checked against: `above` or `below` a temperature
(°C), on a measurement's maximum, minimum, mean or median (the maximum by default above, the minimum below; a spot's
are all its one temperature). It checks every measurement, or the ones chosen. For each measurement it checks, it
says one of:

- **crossed**: the statistic is past the limit: over it for `above`, under it for `below`;
- **clear**: it is on the other side, or exactly at the limit;
- **undecided**: the limit lies within the reading's expanded uncertainty, twice its standard uncertainty (k = 2):
  `|value − limit| ≤ 2·u`. This happens only where uncertainties are given (`docs/radiometry.md`), and only for the
  maximum, minimum and mean, which have a propagated uncertainty. The median has none, so it is checked as it is.
  Where uncertainties are given but a reading's is unknown (a pixel it reads has none, or the parameters move an
  uncertainty past its range, so it is refused for the file), the maximum, minimum and mean are undecided too;
- **no reading**: the measurement reads no temperature;
- **no climate**: the alarm checks fRsi or the difference to the inside air (`on`, below), and the inside climate
  it needs (and for fRsi the outside air) is not given.

With the inside climate (`docs/building.md`), an alarm can check what the statistic's temperature makes instead of
the temperature itself (`on`): its temperature factor fRsi (`frsi`, with the outside air too), or its difference to
the inside air in kelvin (`insideDifference`, below zero where colder). The limit is then in that unit, and the
verdict allows for the reading's uncertainty scaled the same way (`docs/building.md`, Insulation alarms).

A measurement read with local parameters is checked as it is read, with them. The reading and the limit are
compared as readings are kept (32-bit floats), so a limit given with a reading's full digits (as the exports and
`inspect --json` write it) is at that reading, not past it. What is shown is rounded (one decimal) and is not what is
compared: a reading of 22.04 °C shows as 22.0 °C, and is above a limit of 22 (an alarm on fRsi or the difference is
compared where its limit lies on the temperature scale, so it says what that limit on the temperature says). Removing a
measurement removes the alarms that checked only it; the others keep checking the measurements left (none, after
the last one). Names are checked as a measurement's
are, and unique among the alarms (ignoring case); the default is `T1`, `T2`, …. A limit is finite and below 10⁶ in
size. At most 100 alarms. Copying measurements to another image leaves them behind.

In the viewer: **+ Alarm** in the Measurements card (or Measure › **Alarm**) adds one that checks every measurement,
above the image's hottest temperature (rounded up, plus 1 °C), so the image's own temperatures start clear (a
measurement with local parameters may read hotter). Its row shows its name (click to rename it) and how many
measurements cross it, or are undecided ("no reading" when none it checks has a temperature, "no climate" when it
lacks the climate); below it, the statistic, with the inside climate what of it is checked (temperature, fRsi or
− inside air), the side, the limit in the unit shown (given at Enter or when the field is left), and the
measurements it checks (all, or a choice). Its ✕ removes it. A measurement's row shows ▲ for an
alarm it crosses above, ▼ for one below (in red), or ? for one undecided (in amber), with what each alarm says on
hover; its label on the image shows the same mark. The colour bar marks each limit in the range with a red line (an
alarm on fRsi or the difference, where its limit lies on the temperature scale).
Commands `measure.addThreshold` (`above` or `below`, `of`, `on`, `only`, `name`), `measure.setThreshold` (`index`,
`alarm`, then what changes; `only: null` for every measurement; `on` without a limit keeps the limit where it lies on
the temperature scale) and `measure.removeThreshold` (`index`, `alarm`). `alarm`, the
alarm's name now, is optional: given, the call is refused unless the alarm at `index` has that name, as `of` for
formulas. `planck-cli inspect --alarm "[NAME=]above|below:LIMIT[:STAT][:ON][@A,B,…]"` (repeatable; the limit in
°C, or in ON's unit (`frsi`, `insideDifference`, with the saved analysis's climate; STAT and ON in either order),
measurements by name after the first `@`, the alarm's name before the first `=` ahead of it, so the alarm's name
cannot hold `@` or `=` there and the measurements' names cannot hold `,`; a malformed one, an empty or invalid name
included, is a usage error, exit 2), whose text output has an `alarm NAME (RULE): …` line (as `max above 60 °C`,
`fRsi of min below 0.7`) and whose `--json` has `thresholds`, as the measurements export writes them (`crates/thermogram/src/threshold.rs`).

## Size

A measurement's **size on the object** is given in metres: a line's or polyline's length, a region's area (box,
ellipse, polygon, and the regions the magic wand and hot and cold spots give), and for a spot the width of the one
pixel under it (a formula reads a length or area as `NAME.length` or `NAME.area`, see [Formulas](#formulas)). It
is worked out from the lens's horizontal field of view θ and the distance d to the object: one
pixel covers

    p = 2 · d · tan(θ / 2) / width

metres, `width` being the thermal image's width in pixels. The camera is taken as a pinhole looking straight at a
flat object, its lens without distortion and its pixels square, so a pixel covers the same everywhere in the image.
An object at a slant, a curved one, or a wide lens's distortion at the edges make the true size differ; the size
is a guide, not a survey. A panorama planck stitched (`docs/stitching.md`) has no size: its pixels are angles, not
a lens's, so none is given on it, a field of view given by hand or not.

The size comes from the shape's geometry in pixels, not from which pixels it reads: a box `w × h`, an ellipse
`π/4 · w · h`, a polygon its area inside its corners (the shoelace formula), a line its length from end to end, a
polyline the sum of its segments. Two kinds of polygon are sized by the pixels they read instead (one square pixel
each, the even-odd rule their temperatures are read by): one whose edges cross or touch (a bow tie's two loops
would cancel in the shoelace formula), and one with more than 500 corners, which is not checked for that (the
regions traced from the image run along pixel edges, so their pixels are exactly their area).

Where the two values come from:

- **Field of view:** given by hand if it was; otherwise the file's (FLIR and Testo files store one).
- **Distance:**
  - Where the distance is one of the file's parameters (a radiometric file with an atmosphere model, as FLIR's): a
    measurement's own distance (one of its local parameters) if it has one, the same distance its temperatures are
    read with; otherwise the image's object distance as it is set, so changing it in Parameters changes the
    temperatures and the sizes together. A distance by hand is refused there: it is set as a parameter.
  - Elsewhere: the distance given by hand, or else the one the file stores (InfraTec files store one, without an
    atmosphere model). A measurement's own distance plays no part there (such a file takes none: it would change no
    temperature).

Values given by hand belong to the file they were given for (saved in its analysis), not to the next file opened.
With neither a field of view nor a distance, from the file or by hand, there is no size, and the viewer says
which is missing. A field of view is more than 0° and less than 180°; a distance is 0 m or more and below 10⁶ m,
and gives a size only when more than 0. Sizes are kept to 12 significant digits.

In the viewer, the Measurements card's **Size** line shows the field of view and the distance (a field to type
in, or the object distance set in Parameters), and what one pixel covers (`1 px = 0.62 mm`), or "no size" with
the reason on hover; ↺ goes back to the file's value. A measurement's hover text gives its size on the object
("on the object: 7.40 mm × 5.00 mm (37.0 mm²)"; a measurement with its own distance says so). Shown sizes are in
mm, cm or m, and mm², cm² or m², to three significant digits; exports are in m and m². Command `size.set` (`fov`
in degrees, `distance` in m, each `null` for the file's again; what is left out stays). `planck-cli inspect --size
"fov=DEG,distance=M"` gives them by hand (either may be left out; a malformed one is a usage error, exit 2); its
text output has a `scale: …` line and a `size …` line under each measurement that has one, and its `--json` has
`size` at the top and in each measurement, as the measurements export writes them
(`crates/thermogram/src/size.rs`, `crates/engine/src/size.rs`).
