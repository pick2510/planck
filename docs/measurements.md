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
export's JSON holds them (CSV doesn't); copying measurements to another image leaves them behind
(`crates/thermogram/src/difference.rs`).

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

- **Magic wand** (`measure.wand`, Measure › **Magic wand**, then click the image): the pixels connected to the
  clicked one whose temperature lies within the **tolerance** of its own, both ends included (default ±2 K). Pixels
  inside the region that are warmer or colder are left out, as holes.
- **Hot and cold spots** (`measure.spots`, Measure › **Hot spots** or **Cold spots**): the regions of pixels at or
  above (at or below) a **threshold**, of at least a **minimum** number of pixels (default 4), the hottest
  (coldest) first by the hottest (coldest) pixel in each, at most a **count** (default 3, at most 20). They are
  named `Hot1`, `Hot2`, … and `Cold1`, …. Without a threshold, it is the image's 95th percentile (5th for cold
  spots): the lowest temperature that at least 95 % of the pixels don't exceed (nearest rank). Unlike a region's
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

## A measurement's own parameters

A measurement can be read with its own emissivity, reflected temperature and distance instead of the image's, for an
object unlike the rest of the scene: a shiny pipe on a painted wall, say (`measure.setParameters`, or Own
parameters in the Parameters card). Its pixels' temperatures are then recomputed from the raw values with the
image's parameters, but with each one it gives in their place; those it leaves out follow the image's, also when
they change later. Everything about the measurement uses them: its reading and percentiles, its histogram, a line's
profile, the uncertainties propagated, its differences, and the statistics saved. The image, the colour scale and
the temperature under the pointer stay the image's. Only radiometric files can do this; a distance needs a file with
an atmosphere model. `measure.clearParameters`, or `null` for one of them, goes back to the image's.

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

| Shape | Add | Change |
|---|---|---|
| Spot | Measure › **Spot**, or double-click the image | drag it |
| Box | Measure › **Box** (in the middle), or Shift+drag | drag its border or label to move it; drag a corner to resize it |
| Ellipse | Measure › **Ellipse** (in the middle), or Ctrl+Shift+drag (Cmd+Shift+drag on a Mac) | drag its outline or label to move it; drag a corner of its box to resize it |
| Polygon | Measure › **Polygon**, then click its corners. Clicking the first corner again, a double-click, or Enter closes it; Backspace takes back a corner, Esc cancels | drag a corner to move it; drag an edge or the label to move the whole polygon |
| Line, polyline | Measure › **Line** or **Polyline**, then click its points | drag a point, or drag along it |
| Region | Measure › **Magic wand**, then click the image (each click adds one, a double-click's second none; the button again, Esc, drawing, another file or showing the visible photo stops it; asking for the next or previous file stops it while the folder is searched, and it comes back if no other file opens), its tolerance in the field beside it; or Measure › **Hot spots** / **Cold spots** | as a polygon |

Boxes and ellipses drawn or resized by hand snap to whole pixels. Polygon corners and line points stay where they
are clicked.
