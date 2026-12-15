- Registration and difference maps on the Compare tab (`docs/compare.md`): Register (`compare.register`) finds the
  shift, turn and scale that lay the file compared over the file shown, on the direction of their edges; Adjust…
  (`compare.registration`) gives or clears one by hand. Registered, the file compared is drawn turned onto the file
  shown and places match by content. Difference (`compare.difference`) shows the file compared less the file shown
  at each pixel, blue to red about no change, with its median and 90 % range; Export › Difference map… (`export.difference`)
  writes it as a marked 32-bit float TIFF in kelvin or as CSV. MCP's `inspect` reports both under `compared`. New
  library module `planck_thermogram::register`; `plain::Map::Difference`.
- Changes a default: while a file is compared, the View tab's Compare group has Register, Adjust… and Difference, and
  the Export tab a Difference map group; a TIFF
  marked as planck's temperature difference map is refused as temperatures, as the other maps are.
