- Building physics, the dew point and surface humidity (roadmap P2, #67): the inside air's temperature and relative
  humidity given by hand (`climate.set`, `climate.clear`; in the viewer, the inspector's Climate card), saved in the
  analysis as `climate`. From them, the dew point (Magnus form, Alduchov and Eskridge 1996, −40 to 50 °C) and each
  pixel's surface relative humidity, shown in the status bar under the pointer, read by formulas (`insideAir`,
  `insideHumidity`, `dewPoint`, a measurement's `.surfaceRh`), and exported as a surface humidity map
  (`export.surfaceHumidity`; Export › Surface humidity…; a marked 32-bit float TIFF or CSV, per cent, never opened as
  temperatures). MCP `inspect` gives `climate` and `temperature_at` `surface_humidity`; `planck-cli inspect` and
  `at` give them from the saved analysis (`docs/building.md`). Changed: the inspector has a Climate card, closed
  until a climate is given (hide it with `ui.card`); `insideAir`, `insideHumidity` and `dewPoint` are parameters'
  names in formulas, so a formula can no longer be named so.
