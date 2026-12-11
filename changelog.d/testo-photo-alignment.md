- testo 883 files get the Overlay view and the photo's edges (those whose photo can be read and is 4:3 and whose
  lens's field of view is recorded and between 1° and 120°, as the camera writes them). Their files store no photo
  alignment, so planck places the thermal image as fitted on testo 883 files (with the 30° lens the photo is 1.94
  times as wide; with another lens the ratio follows its field of view) and checks it for parallax as for FLIR
  files; a note says so. Other Testo models of this layout still have none. An analysis saved for a testo 883 file now keeps its
  alignment (`alignment`), which older planck versions refuse for that file. The status bar and `align.check` say
  "Alignment kept" instead of "Camera alignment kept".

  Changes a default: on testo 883 files the Overlay view, edges and the automatic parallax check are available, so
  an Overlay view or edges chosen for the session now apply to them too, and the parallax check runs for them.
