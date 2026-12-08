- Emissivity masks (roadmap P1): regions of the image read with their own emissivity (and reflected temperature or
  distance where given), giving no readings of their own. They make the picture, so its colour scale, the pointer
  and every measurement without local parameters read them; a measurement's own local parameters win over the mask,
  and where regions overlap the one listed last wins. Commands `mask.add`, `mask.fromMeasurement` (a box, ellipse or
  polygon measurement, a magic wand's region included, made a region), `mask.set` and `mask.remove`; in the viewer,
  the Parameters card's Emissivity mask section, the regions' dashed outlines on the image, and the status bar naming
  the region under the pointer. Saved in the analysis as `mask`; shown by MCP `inspect`, `temperature_at`
  (`mask`), `planck-cli inspect` and `at`; a reading's provenance names the regions part of it is read with
  (`partlyMasked` in the measurements export's JSON, `partly_masked` in MCP and the CLI). Changed defaults: none for
  files without a mask.
