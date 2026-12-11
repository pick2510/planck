- testo 883 files get the Overlay view and the photo's edges (those that record the lens's field of view, as the
  camera writes it). Their files store no photo alignment, so planck places the thermal image as fitted on testo 883
  files (the photo 1.94 times as wide, the lens's field of view taken into account) and checks it for parallax as for FLIR files; a note says so. Other Testo models still have none. An
  analysis saved for a testo 883 file now keeps its alignment (`alignment`), which older planck versions refuse for
  that file. The status bar and `align.check` say "Alignment kept" instead of "Camera alignment kept".

  Changes a default: on testo 883 files the Overlay view, edges and the automatic parallax check are available, so
  an Overlay view or edges chosen for the session now apply to them too, and the parallax check runs for them.
