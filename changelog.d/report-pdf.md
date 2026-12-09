- Report pages as PDF (roadmap P6): Export › Report… › *Save report…* offers PDF, preselected, beside PNG and JPEG, and
  `planck-cli report -o page.pdf` and `export.report` with a `.pdf` path save one. The page lays out exactly as the
  picture does. Its text stays text in the same fonts (embedded as subsets, searchable and copyable), lines and plots
  are vectors, and the pictures are embedded losslessly at their own resolution, a thermal image's pixels kept
  square. The same page gives the same file (`docs/report.md`, PDF). New dependencies: `pdf-writer` and `subsetter`
  (MIT OR Apache-2.0). Changed defaults: the viewer's
  report export preselects PDF instead of PNG.
