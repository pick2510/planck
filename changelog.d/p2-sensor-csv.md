- Sensor logs (roadmap P2, #67): a data logger's CSV of the inside air (temperature and humidity) and the outside
  air gives each thermogram its climate at its capture time, linear between the readings around it if they are at
  most 30 minutes apart (changeable), with a clock offset for a logger that runs behind or ahead (Load sensor log… on
  the Climate card, or `climate.loadLog`, its columns named by header or number; Take climate, `climate.fromLog`;
  `climate.removeLog`). A file with a climate of its own keeps it. The climate taken is saved with the analysis, with
  `climate`'s new `from` naming the log, and the report says it came from there instead of "given by hand"; an
  analysis project remembers the log (`sensors`) and loads it again when opened. Older planck versions refuse an
  analysis with `climate.from` and a project with `sensors`. Only files that carry a capture time (FLIR's
  radiometric JPEGs) can take a climate from a log.
- Leaving an analysis project (Close project, or opening a file it doesn't list) puts away the sensor log it named.
  A climate set through `Session::set_climate` moves a range that follows the climate, as `climate.set` does.
