- Report window (roadmap P6), Export › Report…: the report page as it will be saved, its blocks chosen, moved and
  resized on it with the pointer (in 0.5 mm steps, kept on the page) or by number, added, brought to the front and
  removed; beside it Save report… (PNG or JPEG), the paper, a title's or text's text, the measurement of a profile or
  histogram, the notes, and templates (in a browser, the page's picker and downloads). Pages of any size: custom
  paper (`{"width", "height"}` in mm, 10 to 1000), fitted to its blocks (`report.fitPage`, *Fit to blocks*: a page of
  only the thermal image and the colour bar becomes a picture of just those), the resolution (`dpi`, 72 to 600,
  `report.dpi`) and text sizes for the page and each block (`textScale`, `report.textScale`); `planck-cli report`
  takes `--paper WxH`, `--dpi`, `--text-scale` and `--fit`. A new block, `overlay`: the photo with the thermal image
  inset as the Overlay view shows it, the measurements outlined and named on it. The thermal and overlay
  blocks now follow the view's edges and Smooth pixels too. A default layout for files
  without one of their own: `report.setDefault`, kept in the viewer's settings (`reportTemplate`). The blocks now
  draw through one interface in millimetres (pixels from `report::raster`), so a PDF can later give the same page as
  vectors; the colour bar is one picture instead of hundreds of slivers. Changed defaults: the report's thermal
  image follows the view's edges and Smooth pixels (before: always without edges, each pixel sharp).
