- planck stitches panoramas: frames shot from one standpoint, with any camera, joined into one image whose pixels
  are still temperatures, each as the frame whose centre is nearest measured it (`planck-cli stitch`, the command
  `stitch.run`, `docs/stitching.md`). It needs the frames' field of view (from the file, or given) and an overlap
  between them. How much overlapping frames disagree is reported, and frames it cannot join are left out and named.
  The panorama is saved as a TIFF of temperatures that records its frames, which planck opens as a thermogram
  (without a field of view, so no sizes are measured on it; its temperatures exported as a TIFF keep the record).
