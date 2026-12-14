- Stitching refines the field of view from a full circle when asked (`planck-cli stitch --refine-fov`, the command
  `stitch.run`'s `refineFov`, the panorama window's Refine it from a full circle): starting from the one given or the
  files', it finds the one at which the frames' turns round the circle add up to 360°, and reports it
  (`fov_refined`). For files that don't record their field of view, an estimate given is enough.
- Changes a default: the stitching report has `fov_refined` (null unless refined), and `stitch::Options` has
  `refine_fov` (false by default).
