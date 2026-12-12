- planck reads the older Testo BMT layout that the testo 881 writes: a BMP preview followed by tagged records,
  with the temperatures as 32-bit floats in °C and a 640 × 480 photo. Pixels the camera marks as outside its
  measuring range have no temperature, and a note says how many there are. The files store no photo alignment, so
  planck places the thermal image as fitted on testo 881 files with one lens (the photo 1.03 times as wide; the files
  don't name their lens) for the Overlay view and the photo's edges, and checks it for parallax as for FLIR files; a
  note says so. The camera's emissivity and reflected temperature aren't read. Folder browsing offers these files
  when they are named `.bmt`.
- An analysis is no longer saved over a file that starts as a BMP does (as an older BMT does), like over other
  thermograms and images; nor is an export written over an older BMT, under any name.
  Changes a default: an analysis is refused over any file that starts as a BMP does, whatever its name and
  whatever `replace` says; before, an ordinary BMP there was replaced.
