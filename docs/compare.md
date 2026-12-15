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

- **Left, the file shown; right, the file compared.** Each fits its half. The file shown is drawn as its thermal image
  tab draws it (Thermal, Overlay or photo); the file compared always in the Thermal view, as its photo isn't aligned.
- **One colour scale.** The palette, the colours and their breaks, the transparency and the isotherm are the file
  shown's, set in the inspector as usual. While the range follows the image, it runs from the colder of the two
  coldest temperatures to the hotter of the two hottest, so a colour is the same temperature on either side (the
  thermal image's tab and its exports use it too while the comparison is open). A range set by hand is both sides'.
- **The same place on both.** The wheel or a pinch over either picture zooms both about the pointer; a drag moves
  both; Fit, Zoom in, Zoom out and 1:1 on the ribbon (F, +, −, 1) act on both while the tab shows (1:1: the file
  shown's picture pixel for pixel). Places match by where they lie in each thermal image, as a fraction of its width
  and height: the images are not registered (aligned on their content) yet, so a camera that moved between the
  shots shows the same fraction, not the same spot.
- **The pointer on both.** Over one picture, the same place is marked on the other, and each half's caption gives the
  temperature of its pixel there.

Another file opened (Previous, Next, the strip) replaces the left side; the comparison stays. Closing the file shown
closes it too. A measuring tool chosen shows the thermal image's tab, to measure on.
