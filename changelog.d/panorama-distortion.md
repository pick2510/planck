- Stitching corrects lens distortion, given (`planck-cli stitch --distortion`, `stitch.run`'s `distortion`) or
  estimated from the frames' overlaps (`--estimate-distortion`, `estimateDistortion`, the panorama window's Lens:
  Correct its distortion), and reports it (`distortion`, `distortion_fit`).
- Changes a default: none for existing calls (no distortion unless given or estimated); the stitching report has
  `distortion` (0 unless corrected) and `distortion_fit` (null unless estimated), and `stitch::Options` has
  `distortion` and `estimate_distortion`.
