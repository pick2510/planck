# Validation: how planck's temperatures are checked

planck's temperatures are checked at three levels. This page covers the second and lists the references it rests
on. It is the reference manifest of roadmap P0.

| Level | Question | Where | State |
|---|---|---|---|
| Mathematical | Does planck compute what the published equations say? | [radiometry.md](radiometry.md) | done for every equation planck uses |
| Software | Does planck give the temperatures the camera makers' software gives for the same file? | this page | the tool is ready; few references so far |
| Physical | Are the temperatures right, against a calibrated black-body source? | – | **not done: no camera model is physically validated** |

## Comparing with other software

`planck-cli compare FILE REFERENCE` compares FILE's temperatures pixel by pixel with REFERENCE, an image of the same
size from other software. The engine command `measure.compare` does the same (`planck-cli run --cmd`); the viewer
has no control for it yet. A saved analysis beside FILE (`docs/analysis.md`) is applied first, its parameters
included: `--no-analysis` compares the temperatures from the file's own parameters.

```sh
planck-cli compare IR_0001.jpg exported.csv --csv-unit c          # a CSV export, one image row per line
planck-cli compare IR_0001.jpg exported.tif --emissivity 0.9      # with other measurement parameters
planck-cli compare IR_0001.jpg exported.csv --check --json        # exit 1 unless every target is met
```

- **References:** a TIFF (32-bit float °C or 16-bit centikelvin) or 16-bit PNG (centikelvin) in planck's own
  formats ([formats.md](formats.md)), or a CSV or text file with one image row per line (planck's own CSV export
  among them). CSV fields are separated by `;`, a tab, `,` or spaces, and may be quoted (except with spaces); a
  decimal comma is allowed, with `,` separating the fields only in quotes. Header lines before the first
  all-number line are skipped, as are spacer lines of quoted empty fields (`"";""`) there, and so are lines of
  separators only; an empty field or `NaN` is a pixel without a temperature. A header line made only of numbers
  (image dimensions, column numbers) cannot be told from data: remove it first. An empty, unquoted last field in
  the first data line reads as a trailing separator: write a missing last pixel there as `NaN` or `""`.
- **Measures**, in kelvin, of FILE − REFERENCE over the pixels with a temperature in both: mean bias, mean
  absolute error, root mean square error, and the largest deviation with its pixel. Pixels with a temperature in
  only one of them are counted, not compared, and a comparison with any such pixel meets no target as a whole
  (`--check` fails): the two programs disagree on where there is a temperature.
- **Targets**, the roadmap's provisional software verification targets: |mean bias| ≤ 0.05 K, mean absolute error
  ≤ 0.1 K, root mean square error ≤ 0.15 K, largest deviation ≤ 0.5 K. They are for software against software,
  not a camera's accuracy.
- **Precision of the reference.** A reference rounded to fewer digits cannot agree more closely than its rounding:
  a CSV with one decimal is off by up to 0.05 K everywhere, a 16-bit PNG by up to 0.005 K. A result is read
  against the reference's precision, and each entry below states it.

## Reference collection

Each reference names the software and version that made it, the settings, its precision, whether it may be
published, and what the comparison gave. Files that may not be published stay with the maintainer; their results
are recorded here nevertheless.

| File | Reference | Made with | Precision | Published | Result |
|---|---|---|---|---|---|
| `testfiles/IR000574_epsilon_0.3.BMT`, `…_0.6.BMT`, `…_0.6_ambchanged.BMT`, `…_0.6_refl0.BMT`, `…_0.6_refl40.BMT` (saved by testo IRSoft with other emissivity, reflected temperature, air temperature and humidity) | the temperatures of `testfiles/IR000574.BMT` | planck, reading the original | exact | yes | identical in all 76 800 pixels (test: `the_testo_variants_saved_with_other_parameters_hold_the_cameras_temperatures`). **A consistency check, not a comparison with other software:** it shows that planck reads the camera's stored values and ignores the rewritten parameters ([formats.md](formats.md), Testo BMT); it would pass with a wrong scaling too |
| an InfraTec VarioSCAN hr file (the maintainer's, not committed) | 8 measurement points read in IRBIS 2.2 | InfraTec IRBIS 2.2; ε 0.9 and 1.0, 100 m | 0.1 °C | no | all 8 agree after rounding to 0.1 °C, at 0.0 to 20.5 °C ([formats.md](formats.md), InfraTec IRB) |
| `testfiles/infratec_varioscan-hr_*.irb` | the `.bmp` beside each | the camera, and IRBIS's control software | colour pictures, not temperatures | yes | not a temperature reference |
| `testfiles/flir_c2.jpg` | none yet | – | – | – | – |

Still needed, for each format: a full-image temperature export (CSV) from the maker's own software for the same
file, with the software's version and the parameters it used. With one, `planck-cli compare` gives the pixel-wise
result for this table.

## What is validated, by format

| Format | Equations ([radiometry.md](radiometry.md)) | Against the maker's software or camera | Physically |
|---|---|---|---|
| Radiometric JPEG, FFF | verified | not yet: metadata checked against ExifTool only | no |
| InfraTec IRB | verified | IRBIS 2.2: 8 points, one long-wave camera, 0.0 to 20.5 °C | no |
| testo BMT | – (temperatures are stored, not computed) | the camera: its stored values against its own preview picture, within 0.2 K | no |
| testo BMT, older layout (testo 881) | – (temperatures are stored, not computed) | the camera, in the 126 files of a public dataset (not committed): the maximum it stored lies on the image's in every file, the minimum in the 107 without pixels outside the range; its preview shows the same picture (not compared colour by colour) | no |
| TIFF, PNG (planck's own) | – | round trip in the tests | – |
