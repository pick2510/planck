- Physical size (roadmap P1, physical distance and area): a measurement's length or area on the object in metres,
  and a spot's pixel width, from the lens's horizontal field of view and the object distance (pinhole camera, flat
  object facing it). Each comes from the file (FLIR stores both, Testo the field of view, InfraTec a distance) or is
  given by hand; the distance is the object distance in use, a measurement's own local distance where it has one,
  and is set as a parameter where it is one (a distance by hand is then refused). Without them there is no size, and
  the viewer says why. The inspector's Measurements card has a Size line (field of view, distance, `1 px = …`), and a
  measurement's hover text gives its size. Command `size.set` (`fov`, `distance`; `null` for the file's);
  `planck-cli inspect --size "fov=DEG,distance=M"` (`scale:` and `size` lines; `size` in `--json`). The saved
  analysis keeps the values given by hand (`size`, written only when there are any; still version 1), the
  measurements export's JSON has each measurement's `size` and the image's scale, its CSV `pixel_m`, `length_m`,
  `area_m2` columns, and the MCP server's `inspect` gives them. Changed defaults: for a file with a field of view and
  distance (FLIR's), the measurements export gains those columns and fields, `planck-cli inspect` a `scale:` line
  and `size` lines, MCP `inspect` the `size` fields, and a measurement's hover text its size; the Measurements card
  has a Size line when there are measurements.
