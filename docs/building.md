# Building physics

What planck works out for a building's inside surfaces from a thermogram, the inside air and the outside air: the dew
point, each surface's relative humidity, its temperature factor fRsi, and the surfaces at risk of mould or
condensation (roadmap P2, #67).

## The inside climate

The inside air's temperature and relative humidity, **given by hand** for the open file: `climate.set` with `air`
(°C) and `humidity` (%), removed with `climate.clear`. In the viewer, the inspector's Climate card (closed until one
is given), with the temperature in the unit shown. It is saved in the analysis as `climate` (`docs/analysis.md`).

It can also come from a **sensor log** (below), naming it: then the analysis saves where it came from.

It is not taken from the file. A camera's air temperature and humidity are its atmospheric correction's, for the air
between it and the object; many cameras store their defaults there. Nothing is assumed: without a climate there is no
dew point and no surface humidity.

The air temperature must be from −40 to 50 °C (the formula's range, below) and the humidity above 0 and at most
100 %.

The **outside air's temperature** is given with it, also by hand: `climate.set`'s `outside` (°C; left out, the one
given is kept; `null` removes it). It must be from −40 to 50 °C and at least 1 K below the inside air's: fRsi divides by
the difference. A small difference makes fRsi uncertain (a 0.5 K error in a surface temperature is 0.05 in fRsi at
10 K, 0.025 at 20 K); thermographic surveys of buildings are usually made with a large one. `climate.clear` removes the
outside temperature and the risk settings with the climate.

## Dew point and surface humidity

The saturation vapour pressure over water is the Magnus form with the coefficients of Alduchov and Eskridge (1996),
"Improved Magnus form approximation of saturation vapor pressure", *Journal of Applied Meteorology* 35(4), 601–609
(their AERK):

    e_s(t) = 6.1094 hPa · exp(17.625 · t / (t + 243.04 °C))

They recommend it from −40 to 50 °C, where it is within 0.4 % of the reference values. planck's tests check that
against two independent references computed in the tests (Wagner and Pruß 2002 from 0 °C up, Murphy and Koop 2005
below), every 0.5 °C over the whole range.

- **Vapour pressure** of the inside air: `e = RH / 100 · e_s(t_air)`.
- **Dew point**: the temperature at which that air is saturated, `e_s(t_d) = e`, solved exactly for the Magnus form:
  `γ = ln(RH / 100) + 17.625 · t / (243.04 + t)`, `t_d = 243.04 · γ / (17.625 − γ)`. For 20 °C and 50 % it is
  9.3 °C. None where it falls below −40 °C (very dry cold air).
- **Surface humidity** at a surface of temperature `t_s`: the relative humidity the inside air has where it touches
  it, `RH_s = 100 · e / e_s(t_s)` (its vapour pressure is the room's; only the saturation pressure changes). It is the
  air's own humidity at the air's temperature, 100 % at the dew point, and **above 100 % below it**, where water
  would condense: the value is not capped, so how far below shows. None for a surface temperature outside −40 to
  50 °C.

Over water also below 0 °C: dew, not frost. EN ISO 13788 differs there: below 0 °C it takes the saturation pressure
over ice (a second Magnus branch), which is lower. So below 0 °C planck's dew point and surface humidity are not that
standard's (its surface humidity, over ice, is higher); from 0 °C up both are over water, with slightly different
coefficients (within the 0.4 % above).

The surface temperature is the temperature planck shows at the pixel: read with the file's parameters, the
emissivity mask and image, and the measurements' local parameters, as everywhere. A wrong emissivity gives a wrong
surface humidity. No uncertainty is propagated into these maps yet (roadmap P2); an alarm on fRsi carries its
reading's (below). The share at risk can be read in a formula (`m[0].atRisk`).

## The temperature factor fRsi

EN ISO 13788 (and EN ISO 10211) define the temperature factor of an inside surface as

    fRsi = (θsi − θe) / (θi − θe)

θsi the surface temperature, θi the inside air's and θe the outside air's. It is 1 for a surface at the inside air's
temperature and 0 for one at the outside's. In steady state it depends little on the day's temperatures, unlike a
surface temperature; a thermogram, though, is a moment, after hours of changing outside temperatures, sun and
heating, so its fRsi is that moment's. planck works it out per pixel from the temperature shown, with the inside and
outside air temperatures given; none without the outside temperature.

EN ISO 13788 also works out a **minimum fRsi** for a climate: the fRsi of a surface at the critical surface humidity
(below). planck shows the same with the temperatures given ("Minimum fRsi 0.63" for 20 °C, 50 % and 0 °C outside);
above 1 where the inside air is already more humid than the limit.

**What these are, and what they are not.** EN ISO 13788 applies its criterion to monthly mean conditions in steady
state: the critical month's outside temperature, a design inside humidity with a safety margin, and a design fRsi
worked out with its standard inside surface resistance. planck's values are from one thermogram, with the air
temperatures and humidity given for that moment and the real heat transfer at the surface: an indicator for finding
the surfaces worth a closer look, not an assessment to that standard.

## Surfaces at risk of mould or condensation

A surface is at risk where its temperature is at or below the **critical surface temperature**, the higher of:

- the temperature at which the inside air reaches the **surface humidity limit** there: 80 % by default, EN ISO
  13788's critical surface humidity for mould growth; 100 % is the dew point, condensation. From 50 to 100 %
  (`risk.set`'s `humidity`). It is the surface humidity's formula solved for the surface temperature:
  `e_s(θ) = 100 · e / limit`, inverted as the dew point is. For 20 °C and 50 % at 80 % it is 12.6 °C. Where the inside
  air is more humid than the limit (90 % with an 80 % limit), it is above the air's temperature: surfaces somewhat
  warmer than the air are at risk too. Past the formula's top it is 50 °C: every surface temperature it covers is at
  risk.
- with an **fRsi limit** (`risk.set`'s `frsi`, above 0 and below 1; none by default) and the outside temperature, the
  temperature at which fRsi falls to it: `θe + fRsi · (θi − θe)`. Some national rules set such a fixed limit; give the
  one that applies.

The humidity criterion alone is the same as comparing with the minimum fRsi above: a surface below the critical
temperature is one whose fRsi is below that minimum.

Since each criterion is a surface temperature, the risk is one threshold on the temperatures shown:

- **On the picture** (`risk.set`'s `show`; in the viewer "Show surfaces at risk" in the Climate card): the pixels at
  or below the critical temperature in cyan, over the palette, the isotherm and the transparency. The colour bar shows
  the band in cyan too. Off by default. With a rainbow palette, whose cold end has blues near cyan, the iron or grey
  palette shows them more clearly.
- **Each measurement's share at risk**: the share (%) of the temperatures it reads (`.pixels`) at or below the
  critical temperature, read with its own local parameters if it has them. Shown in its row in the Measurements card
  ("at risk 12 %"), and read by formulas as `.atRisk`.

The risk settings are saved in the analysis as `risk` (`humidity`, `frsi`, `show`), only when they are not the
defaults.

## Insulation alarms

An alarm (`docs/measurements.md`, Alarms) checks a measurement's maximum, minimum, mean or median. With the inside
climate it can check what that statistic's temperature θ makes, rather than θ itself (`on`):

- **`frsi`**: its fRsi, `(θ − θe) / (θi − θe)`, with the outside temperature: as `below 0.7` on the minimum, for a
  measurement whose coldest pixel has an fRsi below 0.7. Unitless.
- **`insideDifference`**: its difference to the inside air, `θ − θi`, in kelvin, below zero where the surface is
  colder: as `below -5` on the minimum, for one whose coldest pixel is more than 5 K below the inside air.

Each is the temperature scaled, so an alarm on it says what an alarm on the temperature it stands for says: `below
0.7` on fRsi, with 20 °C inside and 0 °C outside, is `below 14` on the temperature. The colour bar marks it there.
The climate is given by hand, without an uncertainty, so the reading's carries over (fRsi's is the temperature's
divided by `θi − θe`): planck checks such a limit where it lies on the temperature scale, against the reading and
its uncertainty there, so the verdict, undecided within twice the uncertainty included, is the temperature's. Without the climate it
needs (the inside air, and for fRsi the outside air too), such an alarm says **no climate**; it can't be added then,
but is kept when the climate is cleared, and checks again once it is given.

Changing what an alarm checks without giving a limit keeps the limit where it lies on the temperature scale: an alarm
`below 14` °C changed to fRsi becomes `below 0.7` with 20 °C inside and 0 °C outside. In the viewer the alarm's row
has a menu for it (temperature, fRsi, − inside air) once a climate is given; the limit is then fRsi as it is, or a
difference in kelvin (°F with °F shown). No limit is suggested: EN ISO 13788 works out a minimum fRsi for a climate
(above), and national rules set their own.

## A colour range from the climate

**Fit to climate** (Home › Range, and on the inspector's colour scale; `range.climate`) sets the colour range from
the outside air to the inside air: the colours then stand for fRsi 0 at the cold end to 1 at the warm one, whatever
the day's temperatures. Two thermograms taken on different days, each with its own climate, compare by colour: with
smooth colours or even bands, a surface the same colour in both has the same fRsi (breaks placed by hand, the
transparency thresholds and the isotherm stay at their temperatures, so they don't). It needs both air temperatures
(`climate.set` with `outside`).

The range follows the climate: changed, or the next file's climate, given by hand or by its saved analysis, the range
moves with it. Without a climate (cleared, or a file without one) it stays where it was until one is given. Fit to
image, or a range set by hand, ends it. Switched on by hand, it goes on to the next files, as any colour scale
setting does; a file's saved analysis brings its own colour scale, which goes with that file (`docs/analysis.md`):
following the climate only where that analysis was saved so. It is saved with the colour scale (`scale`'s
`climate`), and `planck-cli render` uses the span of the analysis's climate unless `--min` or `--max` say otherwise.

## A climate from a sensor log

A data logger's CSV of the inside air (temperature and relative humidity) and, if it has one, the outside air's
temperature gives each thermogram its climate at its capture time: **Load sensor log…** on the Climate card, or
`climate.loadLog` with `path` and the columns (`time`, `air`, `humidity`, and `outside` if the log has it), each the
text of its header or its number from 1. In the viewer, a window shows the log's first line to choose them from,
guessing them from its words (the outside air only where a header names it); a column chosen whose header names it
alone in ASCII is given by that header, and the first line the window read is given as `header`: the command
refuses a log whose first line (the first that isn't blank, without a byte order mark, read on its own as UTF-8 or
else Latin-1) is another by then, so a log whose columns moved meanwhile is refused rather than read wrong. On the
desktop the window reads a log's first 64 KiB: one whose first line doesn't end there is refused.

- **The log.** UTF-8 text, or else (a file not UTF-8 throughout) Latin-1, as older Windows programs write `°C`. One
  reading per line, its fields separated by `;`, a tab or `,` (the first line decides: a line before the header
  without one is refused, and one with another separator makes the log read with that one), quoted or not; a decimal comma where `,` doesn't separate the fields, or in quotes (`"21,5"`). Lines before the first whose time reads are its header.
  A line without the time, the inside temperature or the humidity is a gap, passed over; one without the outside
  temperature is a reading without it. A value or a time that doesn't read, after the header, is refused, naming its
  line. Times: ISO 8601 (`2026-01-05T14:30:00`, or with a space; seconds optional), `05.01.2026 14:30`,
  `2026/01/05 14:30`, or seconds since 1970 (UTC; a log whose times so start in 1970 is said, as line numbers taken
  for the time would). With an offset (`+01:00`, `Z`) throughout, the times are instants,
  compared with the capture's instant; without, they are the wall clock, compared with the camera's local time. A
  log mixing the two is refused. At most 64 MiB and a million readings.
- **Between readings.** The climate is linear between the two readings around the capture time if they are at most
  `maxGap` minutes apart (30 by default; the window's "Readings at most … min apart"), or a reading at the capture
  time itself is taken; either way to 0.01, as a climate is given by hand. The outside air only where both readings have it. `offset` (minutes, the
  window's "Logger clock … min behind") is added to the log's times, for a logger whose clock ran behind the
  camera's (negative: ahead).
- **Which files.** While a log is loaded, each file opened without a climate of its own (none in its saved analysis)
  takes the log's, and so does the open one when the log is loaded; the status bar says where it came from, or why
  there is none (no capture time in the file, the log not covering it, readings too far apart). An outside temperature
  less than 1 K below the inside air's is left out, and said; so is an outside temperature given by hand, which a
  climate from the log without one removes. A humidity below 0.01 % is kept as read, not rounded to none. Taken as a file opens, the climate doesn't count as a
  change to save (the log gives it again); taken for the file already open (loading the log, Take climate), it does. Saved, the analysis keeps it, with `climate`'s `from` naming the log (the report then says
  "from the sensor log NAME", not "given by hand"). **Take climate** (`climate.fromLog`) takes it again for the open
  file, in place of one given by hand or saved; given by hand afterwards, it is the file's own again. Remove
  (`climate.removeLog`) unloads the log; the climates taken stay.
- **Projects.** Loaded (or removed) while an analysis project is open, the project names the log (`sensors`, its path
  relative to the project as its files are, with the columns and settings) and is written at once; opening the
  project loads it in place of the one in use before its first file opens. A project naming none puts the one in use
  away (its files take no climate from a log it doesn't name); a log that no longer loads is said, and the project
  opens without one (`planck-cli --project` says it on stderr). A new project names the log in use. Leaving the
  project (Close project, or opening a file it doesn't list) puts its log away with it. A project written while
  naming the log failed (the status bar says so) names it at its next write (saving the analysis, adding a file);
  a project whose log didn't load keeps naming it, and `climate.removeLog` (with no log loaded) takes it out. Loading
  the same log again after a refused write tries the write again. A log whose path isn't UTF-8 text can't be named by a project:
  refused, as a thermogram's is.
- **Capture times.** Only thermograms that carry one can take a climate from a log: FLIR's radiometric JPEGs do.
- In a browser, the page's picker reads the log; `climate.loadLog` with a path refuses there, as other commands
  naming a file do.

## Where they are

- **Under the pointer**: the status bar adds "· surface RH 78 %", and with the outside temperature "· fRsi 0.62".
- **Formulas** (`docs/measurements.md`, Formulas): `insideAir`, `insideHumidity`, `dewPoint` and `outsideAir`, and a
  measurement's `.surfaceRh`, its coldest pixel's surface humidity (the highest it reaches in the measurement; none
  where that pixel is outside −40 to 50 °C), `.frsi`, its coldest pixel's fRsi (its lowest), and `.atRisk`, its share
  at risk in per cent.
- **The surface humidity map**: `export.surfaceHumidity` (Export › Surface humidity…), each pixel's surface humidity in
  per cent, `NaN` where there is none: a 32-bit float TIFF marked as planck's surface humidity map (never opened as
  temperatures, `docs/formats.md`), or CSV text as the temperatures' (one image row per line, no header). The CSV is
  plain numbers, unmarked: what reads a CSV of temperatures (`planck-cli compare`) would take it for one.
- **The fRsi map**: `export.frsi` (Export › fRsi…, with the outside temperature), each pixel's fRsi as the surface
  humidity map is written: a TIFF marked as planck's fRsi map, or CSV.
- **The report**: the `parameters` block names the climate and its dew point, the outside air and the minimum fRsi,
  and, with the surfaces at risk shown, what the cyan marks, in the unit shown (`docs/report.md`). The thermal block
  and the colour bar show the cyan as the viewer does.
- **MCP**: `inspect` gives `climate` (`air`, `humidity`, `dewPoint`, `outside`, `frsiMin`, and `risk`: the limits,
  the `critical` temperature and whether those at risk are `show`n) and each measurement's `at_risk`;
  `temperature_at` gives `surface_humidity` and `frsi`.
- **`planck-cli`**: `inspect` (with the outside air, the minimum fRsi, the critical temperature and each
  measurement's share at risk) and `at` (with fRsi) give them from the file's saved analysis; `planck-cli run FILE --cmd
  'climate.set={"air":20,"humidity":50}' --cmd analysis.save` gives one and saves it (without `analysis.save`, it
  ends with the command).
