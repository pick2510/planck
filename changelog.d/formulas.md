- Custom formulas (roadmap P1): a named number worked out from the measurements' statistics (`Bx1.max`, `Sp1`,
  `m[0].p95`, …, also `std`, `var` and `pixels`), the file's parameters (`emissivity`, `reflected`, `air`, …), the
  formulas above it, numbers, `+ - * / ^`, brackets and `abs`, `sqrt`, `pow`, `min`, `max`, `avg`, with temperatures
  in the unit shown. The grammar and rules are in `docs/measurements.md` ("Formulas"). **+ Formula** in the
  inspector's Measurements card (or Measure › Formula) adds one; its name and text are typed into, its ✕ removes it,
  and renaming a measurement renames it in every formula. Removing a measurement or formula removes the formulas that
  use it. Commands `measure.addFormula`, `measure.setFormula`, `measure.removeFormula` (the last two check the
  formula's name when given it as `of`); `planck-cli inspect --formula "[NAME=]EXPR"` and `--unit c|f|k`, the unit
  formulas count temperatures in (`formulas` and `formula_unit` in `--json`). The saved analysis keeps them
  (`formulas`, by place, written only when there are any; still version 1), the measurements export's JSON holds them
  with `unit.formula`, and the MCP server's `inspect` gives them with `formula_unit`. Formulas count toward the 16 MiB
  a saved analysis may hold: one that would pass it is refused. A refusal quotes at most 40 characters of what was
  typed or read. New icon Formula. Changed defaults: the Measure tab's Add group has one more button, so the groups
  after it move right; the Measurements card has one more add button.
