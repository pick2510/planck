- Emissivity image (roadmap P1): one emissivity per pixel, from 0.01 to 1, imported from a single-band TIFF, a
  grayscale PNG or a CSV file of the image's size (`mask.importEmissivity`; in the viewer, Import emissivity image… in
  the Emissivity mask section, the page's picker in a browser), removed with `mask.removeEmissivity`. Each pixel it
  gives one is read with that emissivity; it lies under the mask's regions and the measurements' local parameters,
  which win where they cover a pixel. No uncertainties are propagated for its pixels. Saved whole in the analysis as
  `emissivityImage` (compressed), so it reopens without the file it came from; shown by MCP `inspect` and
  `temperature_at` (`emissivity_image`), `planck-cli inspect` and `at`, and the status bar; a reading's provenance
  tells where it is read with it (`partlyEmissivityImage` in the measurements export's JSON,
  `partly_emissivity_image` in MCP and the CLI). Changed defaults: none for files without an emissivity image.
