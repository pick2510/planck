# Building physics

What planck works out for a building's inside surfaces from a thermogram and the inside air. For now these are the
dew point and each surface's relative humidity; the condensation and mould risk overlay and the surface temperature
factor (fRsi) follow (roadmap P2, #67).

## The inside climate

The inside air's temperature and relative humidity, **given by hand** for the open file: `climate.set` with `air`
(°C) and `humidity` (%), removed with `climate.clear`. In the viewer, the inspector's Climate card (closed until one
is given), with the temperature in the unit shown. It is saved in the analysis as `climate` (`docs/analysis.md`).

It is not taken from the file. A camera's air temperature and humidity are its atmospheric correction's, for the air
between it and the object; many cameras store their defaults there. Nothing is assumed: without a climate there is no
dew point and no surface humidity.

The air temperature must be from −40 to 50 °C (the formula's range, below) and the humidity above 0 and at most
100 %.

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
surface humidity. No uncertainty is propagated into these yet (roadmap P2).

## Where they are

- **Under the pointer**: the status bar adds "· surface RH 78 %".
- **Formulas** (`docs/measurements.md`, Formulas): `insideAir`, `insideHumidity` and `dewPoint`, and a measurement's
  `.surfaceRh`, its coldest pixel's surface humidity (the highest it reaches in the measurement; none where that pixel
  is outside −40 to 50 °C).
- **The surface humidity map**: `export.surfaceHumidity` (Export › Surface humidity…), each pixel's surface humidity in
  per cent, `NaN` where there is none: a 32-bit float TIFF marked as planck's surface humidity map (never opened as
  temperatures, `docs/formats.md`), or CSV text as the temperatures' (one image row per line, no header). The CSV is
  plain numbers, unmarked: what reads a CSV of temperatures (`planck-cli compare`) would take it for one.
- **The report**: the `parameters` block names the climate and its dew point, in the unit shown (`docs/report.md`).
- **MCP**: `inspect` gives `climate` (`air`, `humidity`, `dewPoint`); `temperature_at` gives `surface_humidity`.
- **`planck-cli`**: `inspect` and `at` give them from the file's saved analysis; `planck-cli run FILE --cmd
  'climate.set={"air":20,"humidity":50}' --cmd analysis.save` gives one and saves it (without `analysis.save`, it
  ends with the command).
