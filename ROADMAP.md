# planck – development roadmap

The roadmap is a sequence of milestones, each with completion criteria, rather than a list of features. Scientific
reliability is a requirement throughout, and clean-room development applies to the whole project. It sets no dates
or version numbers: those depend on the development resources available. It also tells clean-room feasibility
apart from scientific feasibility: an algorithm implemented independently may still need calibration information
that isn't available, or experimental validation.

## Where planck stands

- **Formats:** radiometric JPEG and FFF, BMT and IRB read; single-band TIFF and 16-bit PNG read and written
  (details and provenance in [docs/formats.md](docs/formats.md)).
- **Read from the files:** temperatures, the visible photo, the camera's measurements (spots, boxes, ellipses,
  lines), its palette, camera information and GPS position, as far as each format stores them.
- **Radiometry:** temperatures recomputed from raw sensor values with other measurement parameters (emissivity,
  reflected temperature, window transmission, and where the format models the atmosphere distance, air temperature
  and humidity), for the formats that store raw values; every equation documented with its source and verified in
  the tests ([docs/radiometry.md](docs/radiometry.md)).
- **Uncertainty:** the parameters' uncertainties, as the user assumes them, propagated to every temperature, reading
  and pixel (an uncertainty map).
- **Validation:** temperatures compared pixel by pixel with other software's (`planck-cli compare`); what each format
  is checked against is in [docs/validation.md](docs/validation.md). No camera model is physically validated.
- **Views:** thermal, the visible photo, and the photo with the thermal image inset, with automatic parallax
  correction, fine-tuning by hand and the photo's edges blended in; the hottest and coldest pixels marked.
- **Comparison:** two thermograms side by side in one colour scale, one registered onto the other (shift, turn and
  scale found on their edges, or given), their difference mapped and saved, and the shown file's measurements read
  on both with their change; the pair kept with the analysis.
- **Panoramas:** frames shot from one standpoint, with any camera, stitched into one image whose pixels are still
  measured temperatures; lens distortion corrected when given or estimated from the overlaps, the field of view refined from a full circle, how much the
  frames disagree reported, and the seams shown.
- **Measurements:** spots, boxes, ellipses, polygons, lines and polylines drawn with the tool pane's tools, moved
  and renamed; regions found by temperature (a magic wand, hot and cold spots); each region's statistics and histogram; temperature differences
  between measurements; custom formulas over them; alarm thresholds; each measurement's length or area on the object;
  temperature profiles along lines and polylines, saved as CSV or PNG.
- **Local parameters:** a measurement read with its own emissivity, reflected temperature and distance; regions
  masked with their own parameters; an emissivity image, one emissivity per pixel; where each reading's parameters
  come from.
- **Building physics:** the inside climate and the outside air given by hand or taken from a data logger's CSV at
  each capture time; the dew point, each pixel's surface humidity and temperature factor fRsi; the surfaces at risk
  of mould or condensation; alarms on fRsi or the difference to the inside air; a colour range fitted to the climate.
- **Saved analyses:** measurements, measurement parameters, colour scale and photo alignment kept in a sidecar
  beside the thermogram, which itself is never written, and applied when it opens again; or several thermograms'
  analyses kept together in a project.
- **Report pages:** a page of the thermal image, the photo or the overlay, the colour bar, the measurements, plots,
  parameters, the source and notes, laid out on the viewer's Report tab on any paper (or fitted to its blocks), its
  blocks drawn on the page from the tool pane, saved as PNG, JPEG or PDF; layouts kept with the analysis and as
  templates.
- **Folders:** a strip of the folder's thermograms as thumbnails, to browse them.
- **Export:** the view as PNG or JPEG, the temperatures as single-band TIFF, 16-bit PNG or CSV, their uncertainty
  map as TIFF, the surface humidity and fRsi as TIFF or CSV, a comparison's difference map as TIFF or CSV, the
  measurements' statistics (with their change on a file compared) as CSV or JSON, and the report page as PNG, JPEG
  or PDF.
- **Colour scale:** palettes, and the range set on the ribbon or by dragging the inspector's colour bar; isotherms,
  transparency below and above limits, and discrete colours.
- **Copy and paste:** measurements, measurement parameters and the range copied from one image to another; readings
  copied as text for a spreadsheet.
- **Everywhere:** the same viewer on the desktop and in the browser, a command line for every action, an MCP server
  for AI agents (stdio or HTTP), settings kept for the next start, and headless tests and screenshots.

## Project vision

planck aims to become an open-source, cross-platform and manufacturer-independent application for quantitative
thermography, scientific thermal image analysis and building diagnostics.

The project prioritises:

- Scientifically accurate radiometric calculations
- Reproducible and transparent analysis
- Manufacturer-independent file format support
- Cross-platform compatibility
- Interactive and programmatic workflows
- Interoperability with scientific software
- Clean-room implementation of proprietary functionality

The objective is a competitive alternative to the analysis software camera makers supply with their cameras,
with particular strengths in scientific applications and automation.

## Development principles

### Scientific integrity

- Base physical calculations on published scientific literature and documented equations.
- Distinguish mathematical verification, software equivalence and physical measurement validation.
- Document assumptions, numerical limitations and unsupported functionality.
- Preserve radiometric data throughout processing.
- Distinguish measured, reconstructed and interpolated temperatures.
- Never apply unsupported radiometric corrections silently.

### Clean-room implementation

- Use publicly documented specifications, scientific literature and independently acquired data.
- Use manufacturer software only as a black-box reference, where legally permitted.
- Do not copy or translate proprietary source code or decompiled implementations.
- Document the provenance of algorithms, format specifications and test datasets.
- Verify redistribution rights for all test fixtures and reference data.
- Review the applicable licences before using proprietary SDKs or investigating undocumented formats.
- Where necessary, separate format investigation from implementation through independently written
  specifications.
- Clearly identify features that need proprietary calibration information.

### Software architecture

- Keep radiometric processing, file decoding, analysis and presentation separate.
- Share core functionality between the desktop, the command line and the browser where technically feasible.
- Keep scientific calculations independent of the GUI.
- Preserve reproducibility through explicit analysis parameters.
- Keep project formats backward-compatible where possible.
- Provide automated tests for all scientific functionality.
- Prefer open, documented data formats.

---

## P0 – Scientific foundation and validation

**Objective:** trustworthy and reproducible radiometric calculations.

### Mathematical verification

- [x] Document all radiometric equations and their scientific references
- [x] Generate synthetic radiometric reference datasets
- [x] Validate the forward and inverse Planck transformations
- [x] Validate numerical stability and physical parameter bounds
- [x] Test the emissivity correction
- [x] Test the reflected temperature correction
- [x] Test the atmospheric transmission correction
- [x] Test the external optics correction
- [x] Analyse the sensitivity to the radiometric parameters

### Independent software validation

- [x] Establish a reference thermogram collection (the manifest in [docs/validation.md](docs/validation.md); few
  references so far)
- [ ] Compare temperature fields against the camera makers' software
- [x] Compare pixel by pixel (`planck-cli compare`: mean bias, MAE, RMSE, largest deviation)
- [ ] Validate across camera models
- [ ] Validate across manufacturers
- [ ] Validate across temperature ranges
- [ ] Validate under varying radiometric correction parameters
- [x] Document the reference software's versions and settings
- [ ] Confirm every measurement shape (areas, ellipses, lines) and cropped picture-in-picture insets with real
  files; so far only spots and full-frame insets are confirmed ([docs/formats.md](docs/formats.md))

### Physical validation

- [ ] Establish controlled experimental validation procedures
- [ ] Validate against calibrated black-body radiation sources
- [ ] Investigate camera-specific measurement uncertainties
- [x] Propagate temperature uncertainty (from uncertainties the user assumes for the parameters;
  [docs/radiometry.md](docs/radiometry.md), section 8)
- [ ] Document the limitations that unavailable calibration information causes

### Quality assurance

- [x] Automated radiometric regression tests
- [x] Reference tests in continuous integration
- [x] A camera compatibility and validation matrix ([docs/validation.md](docs/validation.md))
- [x] Published validation methodology and results (so far: the equations, and few comparisons with the makers'
  software)

### Initial numerical verification targets

| Quantity | Target |
|---|---|
| Absolute mean temperature bias | ≤ 0.05 K |
| Pixel-wise mean absolute error | ≤ 0.1 K |
| Pixel-wise root mean square error | ≤ 0.15 K |
| Maximum absolute deviation | ≤ 0.5 K |
| Analytical round-trip error | ≤ 0.001 K |

These are provisional software verification targets, not physical camera accuracy specifications. Camera-specific
tolerances must allow for calibration uncertainty, export precision and numerical representation.

**Completion criteria:** the supported radiometric calculations are documented, reproducible and covered by
automated validation tests. The physically validated camera models are clearly identified.

---

## P1 – Core thermal image analysis

**Objective:** comprehensive static thermogram analysis, comparable to the standard editions of the camera makers'
software.

### Measurement tools

- [x] Elliptical measurement regions, drawn by hand as well as the cameras' own
- [x] Polygon measurement regions (which pixels each shape reads: `docs/measurements.md`)
- [x] Temperature difference (delta) measurements (`docs/measurements.md`)
- [x] Custom measurement formulas (`docs/measurements.md`, Formulas)
- [x] Automatic detection of local hot and cold spots as measurement regions
- [x] Temperature-based magic wand selection (both as polygons: `docs/measurements.md`)
- [x] Physical distance measurements using calibrated image geometry (from the field of view and object distance:
  `docs/measurements.md`, Size)
- [x] Physical area measurements using calibrated image geometry

### Statistical analysis

- [x] Global temperature histograms
- [x] Regional temperature histograms (`docs/measurements.md`)
- [x] Median temperature
- [x] Temperature percentiles
- [x] Standard deviation and variance
- [x] Temperature distribution visualisation (the inspector's Histogram card)
- [x] Isotherms
- [x] Configurable temperature thresholds (alarm thresholds: `docs/measurements.md`, Alarms)

### Radiometric analysis

- [x] Per-region emissivity correction (a measurement's local parameters: `docs/measurements.md`)
- [x] Pixel-wise emissivity correction (mask regions read pixel by pixel, and an emissivity image)
- [x] Emissivity masks (the analysis key `mask`: `docs/analysis.md`)
- [x] Explicit handling of overlapping measurement regions (in the picture the region listed last wins, and a
  measurement's own parameters win over the mask; each measurement's reading uses its own parameters throughout)
- [x] Radiometric parameter provenance (each reading says where its parameters come from)

Radiometric corrections are only enabled when sufficient underlying radiometric information is available.

### Project persistence and export

- [x] Persistent analysis projects (`NAME.planck-project.json`: `docs/analysis.md`)
- [x] Non-destructive sidecar files (`<file>.planck.json` beside the untouched thermogram: `docs/analysis.md`)
- [x] Measurement region serialisation
- [x] Analysis parameter serialisation
- [x] Temperature matrix CSV export
- [x] Measurement statistics export (CSV or JSON: `docs/formats.md`)
- [x] Reproducible analysis configuration (one saved analysis that `planck-cli` applies to give the viewer's numbers;
  the uncertainties assumed are not saved, and need the same `--u-…` options)

**Completion criteria:** users can perform, save, reopen and reproduce comprehensive quantitative analysis of
individual thermograms.

---

## P2 – Advanced scientific and building physics analysis

**Objective:** specialised capabilities that set planck apart from conventional thermography software.

### Building diagnostics

- [x] Dew-point temperature calculations
- [x] Surface relative humidity maps
- [x] Condensation risk maps
- [x] Insulation alarms
- [x] Surface temperature factor (fRsi) maps
- [x] Configurable building diagnostic thresholds
- [x] Automatic standardised temperature scaling
- [x] Integration of data from external environmental sensors (a data logger's CSV gives a thermogram with a capture
  time its climate there, where the log has readings close enough around it: `docs/building.md`)

### Comparative image analysis

- [x] Synchronised side-by-side comparison: the Compare tab, the file shown beside another, the pointer marked and
  read on both (`docs/compare.md`)
- [x] Synchronised zooming and panning (places matched by content once registered, else by their fraction of each image)
- [x] Common temperature scaling across images: one range over both while it follows the images
- [x] Before and after comparison: the file shown's measurements read on both with their change, and the pair kept
  with the analysis, opened again with it (`docs/compare.md`)
- [x] Thermal image registration: shift, turn and scale found on the images' edges, or given by hand (`docs/compare.md`).
  Follow-ups:
  - [ ] perspective and lens distortion
  - [ ] the difference's uncertainty, with how far the two files' parameters are correlated
- [x] Pixel-wise temperature difference maps: shown on the Compare tab, read under the pointer, saved as TIFF or CSV

### Advanced spatial analysis

- [x] Radiometric panorama stitching: frames from one standpoint, any camera, each pixel as its nearest frame
  measured it (`docs/stitching.md`). Follow-ups:
  - [x] the viewer's window for it (pick a burst, field of view, Stitch, Stop)
  - [x] lens distortion corrected: given, or estimated from the overlaps (no file records it)
  - [x] the field of view refined from a closed loop, for files that don't record it
  - [x] the seams shown, and each pixel's frame (`inspect`, the viewer)
- [ ] Radiometric image mosaics
- [ ] Interactive 3D temperature surface visualisation
- [ ] Spatial temperature gradient maps
- [ ] Measurement uncertainty propagated into derived quantities

**Completion criteria:** planck supports reproducible building diagnostics, comparative thermography and advanced
spatial temperature analysis.

---

## P3 – Image processing and productivity

**Objective:** efficient processing of large thermal image datasets.

### Batch processing

- [ ] Graphical batch processing
- [ ] Batch radiometric parameter correction (for example the measurement parameters of one thermogram applied to
  all the files of a folder, or to those picked together)
- [ ] Batch measurement region assignment
- [ ] Batch temperature data export
- [ ] Batch graph export
- [ ] Batch image rendering
- [ ] Reusable batch processing configurations
- [ ] The same batch workflows in the GUI and on the command line

### Visualisation

- [ ] Custom colour palette editor
- [ ] Histogram equalisation
- [ ] Temperature-dependent blending of the thermal image and the photo
- [x] Picture-in-picture visualisation
- [ ] Image annotations

### Radiometric image processing

- [ ] Radiometric image cropping
- [ ] Radiometric image rotation
- [ ] Export of modified radiometric images
- [ ] Non-destructive geometric transformations
- [ ] Radiometric super-resolution from several frames
- [ ] Explicit distinction between measured and interpolated temperatures

### Desktop integration

- [ ] The window's size and place kept between sessions
- [ ] Thumbnails for file managers
- [ ] Translations

**Completion criteria:** large thermal image collections can be processed reproducibly, both in the GUI and in
automated workflows.

---

## P4 – Manufacturer independence and interoperability

**Objective:** wider camera compatibility, making planck a universal thermography application.

### Formats already read

- [ ] Wider camera compatibility for radiometric JPEG and FFF
- [ ] BMT: temperatures recomputed with other measurement parameters, where feasible (the files store finished
  temperatures)
- [x] BMT: the visible photo aligned with the thermal image, for the testo 883 (a placement fitted on its files,
  `docs/formats.md`)
- [x] BMT: the photo aligned for the testo 881 too (a placement fitted on a public dataset's files)
- [ ] BMT: the photo aligned for other Testo models, and checked with lenses other than the 883's 30° one and the
  881's
- [ ] BMT, older layout (testo 881): the camera's emissivity, reflected temperature and capture time read, once
  files with other settings tell which fields hold them
- [ ] Compressed IRB files
- [ ] Compatibility with further versions of each format
- [ ] Documented radiometric capabilities for each format

### Further manufacturers

- [ ] IS2, reading and, where the format allows, writing
- [ ] IRG, reading and, where the format allows, writing
- [ ] Radiometric JPEG from drone cameras (R-JPEG)
- [ ] Further radiometric formats, prioritised by the sample files and documentation available

### Scientific interoperability

- [ ] Universal temperature raster import and export
- [ ] NetCDF export
- [ ] HDF5 export
- [ ] A standardised representation of radiometric metadata
- [ ] An open radiometric exchange format
- [ ] A documented programmatic analysis API

### Requirements for every new format

- Documented provenance of the specification
- Clean-room implementation where required
- Legally distributable test fixtures
- Automated parser tests
- Malformed input tests
- Numerical temperature validation
- An explicit declaration of its radiometric capabilities
- Its camera-specific limitations

**Completion criteria:** each supported format has a documented compatibility level, validation status and
radiometric capability profile.

---

## P5 – Temporal analysis and radiometric video

**Objective:** dynamic thermography and transient heat transfer experiments.

### Offline temporal analysis

- [ ] Radiometric image sequence import
- [ ] Radiometric video playback
- [ ] Radiometric video analysis
- [ ] Temperature time-series analysis
- [ ] Temporal temperature profiles
- [ ] Temporal temperature statistics
- [ ] Temperature trend analysis
- [ ] Hot and cold spots tracked across sequences
- [ ] Image sequence registration
- [ ] Video segmentation
- [ ] Measurement regions tracked over time
- [ ] Time-series data export
- [ ] Non-radiometric video export

### Live acquisition

- [ ] Live radiometric camera streaming
- [ ] Radiometric video recording
- [ ] Simultaneous thermal and visible streaming
- [ ] Multi-camera acquisition
- [ ] Synchronisation with external sensors
- [ ] Remote camera control

### Acquisition requirements

- Preserve the original radiometric measurements.
- Keep accurate timestamps.
- Document dropped frames and acquisition limitations.
- Keep hardware-specific integrations apart from the analysis core.
- Prefer documented interfaces and SDKs with compatible licences.

**Completion criteria:** users can analyse transient thermal processes and export reproducible spatiotemporal
temperature datasets.

---

## P6 – Reporting and documentation

**Objective:** professional thermographic surveys and scientific documentation.

- [x] Report pages laid out from the thermal image, the photo, the colour bar, the measurements' table, profiles and
  notes, exported as one picture (the engine, `planck-cli report`, MCP and the viewer's Report tab)
- [x] PDF reports (text as text in the embedded fonts, shapes as vectors, pictures at their own resolution)
- [x] Custom report templates (template files, and a default layout kept in the viewer's settings)
- [x] Automatic measurement tables
- [x] Embedded temperature profiles
- [x] Embedded histograms
- [ ] Embedded temperature uncertainty
- [ ] Text annotations
- [ ] Voice annotations
- [ ] Before and after comparison reports
- [ ] Batch report generation
- [x] The radiometric parameters included automatically
- [x] The analysis provenance included automatically

**Completion criteria:** analysis projects can be turned into reproducible scientific and professional inspection
reports.

---

## P7 – Industrial inspection and connectivity

**Objective:** professional industrial inspection workflows.

- [ ] Inspection routes
- [ ] Asset management
- [ ] Recognition of measurement sites
- [ ] Automatic defect classification
- [ ] Wireless camera connectivity
- [ ] Automated inspection workflows
- [ ] Historical asset temperature analysis
- [ ] Configurable inspection alarms

**Completion criteria:** planck supports repeatable inspection workflows and long-term asset monitoring.

---

## Continuous requirements

These apply to every milestone:

- Scientific correctness
- Clean-room compliance
- Automated unit and integration tests
- Numerical regression tests
- Robust file parsers, with fuzz testing
- Memory safety
- Performance benchmarks
- Cross-platform compatibility
- The same features on the desktop, the command line and in the browser where feasible
- An accessible user interface
- User and developer documentation
- Dependency and licence audits
- Reproducible builds
- Backward-compatible project serialisation

## Milestone dependencies

- P0 is the scientific foundation of every later milestone.
- P1 builds the measurement and project infrastructure that P2, P3 and P6 need.
- P2 builds the advanced scientific workflows.
- P3 extends single-image analysis into reproducible batch workflows.
- P4 can run in parallel with P1 to P3, subject to each format's validation.
- P5 builds on the validated radiometric and measurement infrastructure.
- P6 can start once project persistence and measurement serialisation are stable.
- P7 builds on acquisition, reporting and the project infrastructure.

P0 validation continues as cameras, formats and algorithms are added.

## Feasibility classes

Each development issue gets one of these classes:

| Class | Meaning |
|---|---|
| Open | Implementable from published equations, open specifications or standard algorithms |
| Black-box | Needs independently obtained reference outputs or lawful behavioural analysis |
| Experimental | Needs physical measurements or laboratory validation |
| Format-dependent | Needs further file format investigation |
| Hardware-dependent | Needs access to specific cameras or acquisition devices |
| SDK-dependent | Needs an external manufacturer SDK or documented interface |
| Blocked | The information needed is unavailable, or licensing prevents implementation |

No feature is presented as fully supported before its technical and scientific limitations are known.

## Release strategy

| Release | Contents |
|---|---|
| A – Validated scientific core | P0 mathematical and software validation; P1's essential measurement and statistical tools; first project persistence |
| B – Scientific thermography workstation | All of P1; P2 advanced scientific analysis; P3 batch processing; first physical validation |
| C – Universal thermography platform | P4 wider manufacturer support; scientific interoperability; wider physical validation; P6 reporting |
| D – Dynamic thermography platform | P5 temporal analysis; radiometric video; live acquisition; experimental workflows |
| E – Professional inspection platform | P7 industrial inspection; asset management; automated inspection workflows |

## Priorities

| Milestone | Scientific value | Effort | Priority |
|---|---|---|---|
| P0 – Validation | Critical | Medium to high | Essential |
| P1 – Core analysis | Very high | Medium | Essential |
| P2 – Scientific analysis | Very high | High | High |
| P3 – Productivity | High | Medium | High |
| P4 – Compatibility | Very high | High | High, in parallel |
| P5 – Video | High | Very high | Medium |
| P6 – Reporting | Medium | Medium | Medium |
| P7 – Industrial inspection | Low to medium | High | Optional |

## Long-term objective

planck aims to exceed proprietary thermography software in scientific transparency, reproducibility,
interoperability, manufacturer independence and programmability, rather than merely to replicate proprietary
feature sets.
