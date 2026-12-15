# Comparing two thermograms

The Compare tab shows the file shown beside another one: the same wall before and after insulating it, two sides
of a building, two cameras on one scene. Both show the same place, in the same colours.

## Opening a comparison

- **View › Compare…** lists the folder's other thermograms (in a browser, the files given together); **Other
  file…** picks one anywhere (in a browser, with the page's picker). The same menu closes the comparison.
- **A thumbnail's menu** in the folder strip: right-click it, then **Compare with the shown file**.
- **Commands:** `compare.open` with `path` (a file) or `index` (the folder's file at that place, from 0, as the strip
  counts; in a browser only the index, as no path names a file there), and `compare.close`. `ui.compare` shows the
  tab, or the thermal image's.

The file compared opens as it would on its own: with its sidecar's parameters, measurements and emissivity mask
where it has one (an open project's analysis of it is not used). It is read only there: its measurements are shown
with their readings, and nothing of it is changed or saved. To work on it, open it.

## What the tab shows

- **Left, the file shown; right, the file compared.** Each fits its half, both in the Thermal view whatever the thermal
  image's tab shows (the file compared's photo isn't aligned, and places are matched on the thermal images). The uncertainty map, edges and
  photo stay on the thermal image's tab: here both show temperatures.
- **One colour scale.** The palette (with the Camera palette, the file shown's camera's colours on both), the colours
  and their breaks, the transparency and the isotherm are the file shown's, set in the inspector as usual. While the range follows the image, it runs from the colder of the two
  coldest temperatures to the hotter of the two hottest, so a colour is the same temperature on either side (the
  thermal image's tab and its exports use it too while the comparison is open). A range set by hand is both sides'.
- **The same place on both.** The wheel or a pinch over either picture zooms both about the pointer; a drag moves
  both; Fit, Zoom in, Zoom out and 1:1 on the ribbon (F, +, −, 1) act on both while the tab shows (1:1: the file
  shown's picture pixel for pixel). Until the files are registered, places match by where they lie in each thermal
  image, as a fraction of its width and height, so a camera that moved between the shots shows the same fraction,
  not the same spot; registered, they match by content (below).
- **The pointer on both.** Over one picture, the same place is marked on the other, and each half's caption gives the
  temperature of its pixel there.

## Registering

**Register** (View › Compare, `compare.register`) searches for how the file compared lies over the file shown: a
shift, a turn and a scale, as a camera moved a little between the shots, nearer or farther, turned in the hand.
Found, the file compared is drawn turned and moved onto the file shown, so both halves show the same spot of the
object, the pointer and its measurements follow it, and the status bar says what was found.

- **How:** on the direction of each image's edges, without their sign (so a surface warmer in one and colder in the
  other still lines up), as the photo's parallax check does: every shift up to 35 % of the image, turn up to ±12° and
  scale from 0.8 to 1.25 on a small copy, then the best few refined on larger ones. Under a second on any image.
- **Taken** when the edges agree at least 0.15 (1: everywhere they overlap) over at least 30 % of the file shown;
  otherwise refused, with how well the best agreed, and the files stay as they are. A move is kept only if it agrees
  better than none by 0.02; else the images already line up and none is taken.
- **By hand:** **Adjust…** shows the registration (found, given, or none) and changes it. It says how the object
  lies in the file compared against the file shown: moved right and down (pixels of the file compared), turned
  (degrees clockwise) and scaled (larger above 1); **Find** searches again, **None** goes back to the
  images as they are (`compare.registration` with `dx`, `dy`, `angle`, `scale`, those not given as they were; with
  none of them, none).
- A registration belongs to the pair: another file shown or compared drops it. It is not saved.
- Not corrected: lens distortion, perspective (a camera that moved sideways in front of a deep scene), and an object
  that moved or changed shape. The images should show the same object from nearly the same place.

## The difference

**Difference** (`compare.difference`) shows, in place of the file compared, the file compared less the file shown
at each pixel of the file shown, in kelvin: through the registration where there is one (else the same fraction of
each image's width and height), the file compared read between its four nearest pixels. Blue is colder in the file compared, white no
change, red warmer, over a span about no change that holds 99 % of the pixels; under it, the median and the range
of the middle 90 %, and the caption gives the difference under the pointer. Pixels without a temperature in either,
or where the file compared doesn't reach, have none.

Both files' temperatures are as each reads them (their own parameters, local ones included), so a difference also
holds any difference in their parameters. **Export › Difference map…** (`export.difference`) writes it as a 32-bit float
TIFF in kelvin, marked as planck's temperature difference map (never opened as temperatures), or as CSV text, one
image row per line.

## Leaving

Another file opened (Previous, Next, the strip) replaces the left side; the comparison stays (browsing onto the file
compared shows it on both sides). Uncertainties given apply to both. Closing the file shown
closes it too. A measuring tool chosen shows the thermal image's tab, to measure on.
