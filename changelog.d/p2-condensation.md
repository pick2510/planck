- Building physics, fRsi and the surfaces at risk of mould or condensation (roadmap P2, #67): the outside air's
  temperature given with the inside climate (`climate.set`'s `outside`; in the viewer, the Climate card's Outside air)
  gives each surface's temperature factor fRsi (as EN ISO 13788 and EN ISO 10211 define it), under the pointer in the status bar, in
  formulas (`outsideAir`, a measurement's `.frsi`), and as an fRsi map to export (`export.frsi`; Export › fRsi…; a
  32-bit float TIFF marked so that planck never opens it as temperatures, though planck 0.3 and earlier would, or
  plain CSV), with the minimum fRsi worked
  out as EN ISO 13788 does; from one thermogram, these are an indicator, not an assessment to that standard. A surface is at risk at or below the critical surface temperature: where the inside air reaches the
  surface humidity limit (80 % for mould by default, EN ISO 13788's critical surface humidity; 100 % the dew point), or with an fRsi limit given,
  where fRsi falls to it (`risk.set`). The surfaces at risk can be shown in cyan on the picture and the colour bar, and
  each measurement gives its share at risk (its row, formulas' `.atRisk`). Saved in the analysis (`climate`'s
  `outside`, `risk`); the report shows the cyan too, and its parameters block names the outside air, the minimum fRsi
  and what the cyan marks. MCP `inspect` and `planck-cli inspect` give the outside air, the minimum fRsi, the critical
  temperature and each measurement's share at risk; `temperature_at` and `planck-cli at` give fRsi
  (`docs/building.md`). Changed: `outsideAir` is a parameter's name in formulas, as `insideAir` is (a saved formula so
  named still opens); the Climate card, once a climate is given, has the outside air and the risk settings; the
  Export tab has an fRsi group once the outside air is given.
