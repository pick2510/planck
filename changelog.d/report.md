- Report page (roadmap P6): one picture of the open thermogram on A4 or US Letter paper (portrait or landscape) at
  300 dpi, laid out from blocks placed freely: the title, the thermal image with its measurements outlined and
  named, the photo, the colour bar (alarm limits marked), the measurements' table (± uncertainty, size, alarms),
  differences, formulas, a profile, a histogram, the parameters and where they come from, the provenance (the file's
  SHA-256, camera, date, planck's version) and notes. Drawn in software, so the viewer, `planck-cli report` and the
  MCP server's `report` tool give the same pixels; a block never draws outside its rectangle, and what does not fit
  says how much more there is. The layout and notes about the image are kept with the analysis (`report`, `notes`,
  written only when set; still version 1), and layouts in template files (`….planck-report.json`). Commands
  `notes.set`, `report.set`, `report.paper`, `report.loadTemplate`, `report.saveTemplate`, `export.report`;
  `planck-cli report FILE -o page.png [--paper a4|letter] [--landscape] [--template T] [--notes TEXT]`; MCP
  `inspect` gives `notes` and `report`. The viewer's page editor follows. Changed defaults: none.
