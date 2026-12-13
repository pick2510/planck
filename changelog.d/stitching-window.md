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
