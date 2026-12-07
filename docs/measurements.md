# Measurements: which pixels each one reads

Every measurement reads some of the thermogram's pixels and reports their temperatures. A spot shows its one
temperature. Every other shape shows three numbers:

- **minimum** and **maximum**: the lowest and highest temperature among the pixels it reads;
- **mean**: the arithmetic mean of those temperatures, summed in double precision.

A pixel without a temperature (outside the camera's range, or made so by the parameters) is left out of all
three. A shape whose pixels have no temperature at all shows none.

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
  spots): the lowest temperature that at least 95 % of the pixels don't exceed (nearest rank).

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
steep segment. The minimum, maximum and mean are taken over the samples, so such a pixel counts once for each
sample. A profile has at most 100 000 samples.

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
