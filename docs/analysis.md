# The saved analysis (`<file>.planck.json`)

What you do to a thermogram in planck can be saved beside it, in a sidecar file:

- the measurements;
- the measurement parameters;
- the colour scale;
- the photo alignment.

The parameters' uncertainties (Measure › Uncertainty, shown with View › Uncertainty) are not saved in it: they are kept while browsing, for every
file, and an analysis applied or gone back from leaves them and the uncertainty map as they are.

The thermogram itself is never written. The sidecar takes the thermogram's whole name with `.planck.json` after it,
in the same folder (`IR_0001.jpg` → `IR_0001.jpg.planck.json`). Other programs ignore it, and deleting it gives the
file back as the camera wrote it.

## Saving and opening

- **Saving.** A sidecar is written only when asked for:
  - in the viewer, by *Save analysis* (Home › File, the File menu, or Ctrl+S / Cmd+S);
  - by `planck-cli run FILE --cmd analysis.save`.

  When a file with changes not saved is left (another file opened, ←/→, the folder strip, quitting), or another
  analysis is applied over them, the viewer asks: Save, Save as…, Don't save, or Cancel. The header shows *●
  unsaved* while there are such changes. The sidecar is first written under a temporary name, then renamed over the
  old one, so a failed save leaves the old sidecar whole. A large analysis is written without spaces; one that would
  still be over 16 MiB is not saved, and the changes stay unsaved. To prevent this, adding
  measurements (a traced region, hot and cold spots, a drawn shape, `measure.addSpot`, `addBox` or `addEllipse`, a paste,
  `measure.add`) and making one larger when saved (a drag, `measure.setShape`) are refused when the analysis would
  then be over 16 MiB, counting the formulas as saved and the rest as 256 KiB; making one smaller is always taken.
  Adding a formula or making one longer (`measure.addFormula`, `measure.setFormula`) is refused likewise; making one
  shorter is always taken.
  (`planck-cli inspect` and `profile`, which only read, do not check it.)
- **In a browser** there is no folder planck can write to, so saving (and *Save analysis as…*) downloads the
  sidecar under its usual name. The page cannot tell whether the browser's own save dialog was cancelled, so a
  download counts as saved, and the status bar says to save again if it was. Closing or reloading the tab with
  changes not saved makes the browser ask first.
- **A folder that cannot be written** (a camera card, a read-only share): the save fails with the reason in the
  status bar (`planck-cli` exits with 1), nothing is written, and the changes stay on screen. *Save analysis as…*
  (File menu, Ctrl+Shift+S / Cmd+Shift+S, or *Save as…* when the viewer asks before leaving a file) saves it
  elsewhere; on the command line, `analysis.save` with `"path"`. A sidecar saved elsewhere is not found when the file
  opens: apply it with *Apply analysis…*, or `--analysis PATH`.
- **Opening.** When a thermogram opens, its sidecar is applied, and the status bar says so.
  - *File's own* (Home › File; command `analysis.revert`) goes back to what the file holds. The sidecar stays until
    the next save.
  - *Apply analysis…* applies a sidecar saved elsewhere (command `analysis.apply`). In a browser, pick or drop the
    `.planck.json` alone to apply it to the file shown, or together with its thermogram to apply it when the file
    opens. Picked or dropped with thermograms, any `.json` may be an analysis: one whose name fits none of the
    files (the browser renamed a download whose name was taken, `IR_0001.jpg.planck (1).json`) goes to the image
    it was saved for, by the fingerprint below. On the desktop, a `.json` dropped on the window applies to the file
    shown.
  - `planck-cli` applies the sidecar in every command that opens a file, except `thumbnail`, which shows the file as
    the folder strip does. `--analysis PATH` applies another sidecar instead, to the file named (a file `run` opens
    later takes its own); `--no-analysis` ignores them. `render`
    keeps the analysis's palette, fixed range, thresholds and alignment where no option is given (both
    thresholds when neither is; `--stored-alignment` turns the fit off and keeps the shift saved).
  - The colour scale and the alignment setting an analysis brings belong to its file. When the next file is opened,
    each that was not changed since returns to what it was before the analysis was applied; one chosen after it goes
    on with the folder's next file, as any choice does.
  - A file asked for is read in the background. If the analysis shown changes after the file was asked for (also
    while another file is still read before it), the file read is not shown, so the change is not lost; the status
    bar says so.
- **Refused sidecars.** A sidecar is applied whole or not at all. One that cannot be applied is reported (status
  bar; `planck-cli` exits with an error naming `--no-analysis`, except `run`, which reports this on stderr and continues
  without it, also for one given by `--analysis`, so a script can write over it), and the file shows as it is.
  This happens when the sidecar:
  - was saved for another image;
  - comes from a newer planck;
  - is damaged;
  - holds anything planck does not take.

  Such a sidecar is not written over by a plain save. *Save analysis as…* to its name, or the command
  `analysis.save` with `"replace": true`, replaces it.
- **Never a thermogram.** Even with `"replace": true`, planck refuses to save an analysis to the open file, to any
  name with a thermogram's extension, over any file that begins as a thermogram or an image does (whatever its
  name), over a planck project, or over a file larger than 16 MiB. A file that large is larger than any analysis,
  so planck cannot tell what it is: a damaged one must be deleted by hand. The temporary file it writes first has a new name of its own, so no file already there is
  touched.
- **Only what reads back.** An analysis the reader would refuse (a range end past 10⁶ °C, a shape outside the
  image, parameters that give no temperatures) is not saved; the status bar says
  why, and the changes stay unsaved.
- **A sidecar not read.** When the file was opened without its sidecar (`--no-analysis`, or `--analysis` with
  another file) and it was not applied since, or one was written beside it since, a plain save keeps it; *Save
  analysis as…* to its name, or `"replace": true`, writes over it. *File's own* asks first too when there are
  changes not saved.

## Analysis projects (`NAME.planck-project.json`)

A project keeps several thermograms' analyses in one file, for an inspection that spans many images. Each file's
analysis is held exactly as its sidecar would hold it, so everything below about sidecars (what is saved, which image
it belongs to, what is refused) holds for it.

- **Making one.** *New project…* (File menu; command `project.new` with `path`, and `files` to name them, else the
  open file's folder as listed (also while a project is open), without ordinary images that have a thermogram's extension) writes the project at once: the open file with its analysis as it is now (it counts
  as saved, and stays shown), each other file with the analysis the project open holds for it, else its sidecar if
  it has one that is a saved analysis (marked `"planck": "analysis"`, and not nested deeper than a project can
  hold), else none. The files must include the open one, and their names must be
  text (UTF-8, without NUL), with any `..` in them through folders planck can follow (not a link to nothing). The name must end in `.planck-project.json`. A file already there is replaced only when it is a
  planck project that planck reads as one and the command says `"replace": true` (the viewer's save dialog asks first), and never when it is
  the project open.
- **While it is open**, the header names it, the folder strip and ←/→ go through its files in its order (each is
  tried, also one the folder's search would pass over as a photo), a file
  opens with the project's analysis instead of its sidecar, and *Save analysis* (Ctrl+S, `analysis.save` without a
  path) writes the analysis into the project, rewriting the project file (under a temporary name first, as a
  sidecar). *Save analysis as…* still writes a sidecar where asked; to the project's own name it saves into the
  project. An analysis is never saved over a project (also one named as a sidecar, also with `"replace": true`),
  nor over a file larger than any analysis (16 MiB), which planck cannot tell from one. The thermograms and their
  sidecars are never written. A project opened through a link to it is saved to the file the link led to when it was opened (pointing the link
  elsewhere later does not move it); if a link in its path is pointed elsewhere
  after it was opened, a save writes nothing and says so (open it again; where planck can resolve links, so not in a
  WebAssembly build).
- **Kept, not written over.** An analysis the project holds that this file refuses (another image's, a newer
  planck's) is reported as a refused sidecar is, and the file opens as it is. A plain save keeps it; *Save analysis
  as…* to the project's name, or `analysis.save` with `"replace": true`, replaces it; saving or applying a sidecar
  meanwhile does not. A project changed since this
  planck read or wrote it (by another window, `planck-cli`, a sync or a restore: its bytes are compared, not its
  time) is not written over: the save, *Add* or `remove`
  fails and says so, and the changes stay on screen, unsaved. Opening the project again reads what the other wrote
  (the viewer asks first, and the changes are discarded); to keep them, *Save analysis as…* to a file of their own,
  open the project again, and apply it with *Apply analysis…*. (Two planck windows saving the same project at
  the same moment can still both pass this check; only one of the two writes is then kept.)
- *Open project…* (`project.open`) shows its first file that opens (after as many files there that do not open as
  ←/→ would read, 20, it stops and reports this); the viewer asks first about changes not saved.
  *Add files to the project…* (`project.add` with `paths`; a file listed already is left as it is) and
  `project.remove` (`path`; not the open file) change it and save it at once. *Close the project*
  (`project.close`) keeps the open file, lists its folder again, and makes saving write the sidecar (one already
  there is kept unless replaced, as for a file opened without its sidecar). Opening a file the project does not list
  (File › Open, a drop) closes it too.
- `planck-cli`: `--project PATH` takes the named file's analysis from the project instead of its sidecar (an error
  when the project does not list the file); `run … --cmd analysis.save` saves into it. Not with `--analysis` or
  `--no-analysis`.
- **In a browser** there are no folders to name, so there are no projects. Projects are also unavailable over MCP and wherever
  reading is limited to a folder, because a project can list files outside that folder.

```json
{
  "planck": "project",
  "version": 1,
  "savedBy": "planck 0.5.0",
  "files": [
    { "path": "images/IR_0001.jpg", "analysis": { "planck": "analysis", "version": 1, "…": "as a sidecar" } },
    { "path": "images/IR_0002.jpg", "analysis": null }
  ]
}
```

- `sensors`: the sensor log the project's files take their climate from (`docs/building.md`), written only with one:
  its `path` (written as the files' are), and `time`, `air`, `humidity`, `outside`, `maxGap` and `offset` as
  `climate.loadLog` takes them. Read back, any other key, or a missing `path` or column, is refused (planck versions
  from before it refuse a project with it).
- `files`: in order, at most 10 000, each `path` named once. A `path` is relative to the project's folder, with `/`
  between its parts, when the two share a folder below the root; else it is absolute (as is one on another drive),
  also with `/` on Windows. A path that climbs (`..`) is written absolute where read back it would not name the same
  file (a folder reached through a link, or a file missing, which cannot be checked). A folder is not an entry.
  Either form is read. A `..` in a file's name, or the project's own, is resolved as the folders are on disk
  (`link/..` is where the link points; past a folder not there yet, by name), so a file is one entry however it is
  named. A path through a dangling link is kept as given; in a WebAssembly build, which cannot follow links,
  `..` is taken by name. `analysis` is a saved analysis
  (checked when its file opens) or `null`: the file as it is.
- Refused: another `planck` value, a version this planck does not know, any other key, a path given twice, an
  analysis that is not an object or `null`, a project over 256 MiB or one that is no plain file; one whose files
  none open.

## Which image a sidecar belongs to

A sidecar records the image's width, height and fingerprint. The fingerprint is a 64-bit FNV-1a hash taken over the
width and the height (each as a little-endian u64), then over the sensor data:

- for a file with raw values: each raw value as a little-endian u16;
- for a file with finished temperatures: each temperature's f32 bits, little-endian.

The fingerprint is written as `fnv1a64:` and 16 hex digits. A copy or a renamed file keeps its analysis when its
sidecar is copied or renamed with it (on the desktop, a sidecar is found only by its name beside the file). A
different image, or one whose sensor data changed, does not, even with the same name. The visible photo and the
metadata are not part of the fingerprint: a change to them alone is not noticed. The name is stored only to say whose
sidecar it was. The fingerprint is no protection against a deliberately forged sidecar; it only recognises the right
image.

## Version 1

```json
{
  "planck": "analysis",
  "version": 1,
  "savedBy": "planck 0.5.0",
  "file": { "name": "IR_0001.jpg", "width": 320, "height": 240, "fingerprint": "fnv1a64:6fb444d5ec0f21c5" },
  "measurements": [
    { "name": "Sp1", "shape": [160.0, 120.0], "camera": true },
    { "name": "Door", "shape": [10.0, 10.0, 20.0, 15.0], "parameters": { "emissivity": 0.3, "reflected": 15.0 } },
    { "name": "Li1", "shape": [[1.0, 1.0], [30.0, 20.0]] },
    { "name": "El1", "shape": { "ellipse": [5.0, 5.0, 25.0, 15.0] }, "camera": true },
    { "name": "Roof", "shape": { "polygon": [[30.0, 4.0], [60.0, 6.0], [45.0, 25.0]] } }
  ],
  "parameters": { "emissivity": 0.8, "distance": 3.0, "reflected": 20.0, "air": 20.0, "humidity": 50.0, "window": 1.0 },
  "scale": { "palette": "inferno", "auto": false, "low": 5.5, "high": 33.25, "breaks": [10.0, 15.5, 30.0],
             "below": 6.0, "above": null, "isotherm": { "colour": "#ff00ff", "from": 25.5, "to": null } },
  "alignment": { "auto": false, "shift": [2.5, -1.0] },
  "differences": [{ "a": 1, "ofA": "max", "b": 0, "ofB": "max" }],
  "formulas": [{ "name": "Index", "formula": "(m[0] - reflected) / (m[1].max - reflected)" }],
  "thresholds": [{ "name": "Hot", "above": 60.0, "of": "max", "only": [1] }, { "name": "T1", "below": 5.0, "of": "min" }],
  "size": { "fov": 24.0 },
  "climate": { "air": 20.0, "humidity": 50.0, "outside": 0.0 },
  "risk": { "humidity": 80.0, "frsi": 0.7, "show": true },
  "mask": [{ "name": "Glass", "shape": [40.0, 5.0, 12.0, 8.0], "parameters": { "emissivity": 0.85 } }],
  "emissivityImage": { "name": "walls.tif", "width": 320, "height": 240, "values": "eJzt…" },
  "notes": "Seen from the street after the repair.",
  "report": { "paper": "a4", "orientation": "portrait",
              "blocks": [{ "kind": "thermal", "at": [15, 15, 120, 90] }, { "kind": "notes", "at": [15, 110, 180, 30] }] },
  "compare": { "file": "after/IR_0042.jpg", "fingerprint": "fnv1a64:5d1f0c3b8e2a9f47",
               "registration": { "dx": 6.5, "dy": -1.0, "angle": 0.8, "scale": 1.02 }, "difference": true }
}
```

All temperatures are in °C, and all coordinates are thermal pixels, with (0, 0) at the top-left corner of the first
pixel.

- **`measurements`**: all of them, the camera's included, in the order shown. A camera measurement removed in planck
  is left out, so it stays removed. The measurements have these keys:
  - `name`: the name as shown.
  - `shape`: one of these:
    - `[x, y]`: a spot;
    - `[x, y, w, h]`: a box;
    - `[[x, y], …]`: a line (two points) or a polyline (up to 1000 points);
    - `{"ellipse": [x1, y1, x2, y2]}`: an ellipse, by two opposite corners of the box around it;
    - `{"polygon": [[x, y], …]}`: a polygon, three to 20 000 corners.

    Which pixels each shape reads: [`measurements.md`](measurements.md).
  - `camera`: `true` while the measurement is exactly as the camera stored it (the file's own name and shape).
  - `parameters`, only when it has some: the parameters it is read with instead of the image's, as the command
    `measure.setParameters` takes them: `emissivity`, `reflected` (°C) and `distance` (m, files with an atmosphere
    model only). Those it leaves out follow the image's. Refused for files that hold finished temperatures. An older
    planck refuses an analysis with them as a key it does not know; one without them is as before.

  At most 500 measurements. Names are unique, ignoring case, except a name the file itself uses more than once (a
  camera may name two alike), which may be used as often. Each shape must touch the image, unless it is the camera's
  own: a spot lies on it, a box or an ellipse overlaps it, a line or polyline has one of its points on it, and the box
  around a polygon's corners overlaps it. An ellipse or polygon that is not the file's own must hold a pixel's centre,
  and an ellipse needs a width and a height (unless the file holds an ellipse without one).
- **`parameters`**: as the command `params.set` takes them, humidity in percent. `null` for files that hold finished
  temperatures. Only parameters that differ from the file's are applied, so unchanged temperatures stay bit for bit
  the file's.
- **`scale`**: the colour scale. It has these keys:
  - `palette`: a name as `view.palette` takes it.
  - `auto`: `true` makes the range follow the image. When `false`, `low` and `high` give the range.
  - `climate`: `true` makes the range follow the climate, from the outside air to the inside air (`docs/building.md`,
    A colour range from the climate), with `auto` `false` and `low` and `high` its span when saved; left out when
    off (planck versions from before it refuse an analysis with it). Opened, the climate's span replaces `low` and
    `high`; without a climate (or its outside air) they are the range until one is given.
  - `colours` or `breaks`, never both:
    - `colours`: 0 for smooth colours, else 2 to 64 flat colours;
    - `breaks`: breaks placed by hand, rising.
  - `below` and `above`: the transparency thresholds, `null` when off.
  - `isotherm`, only when one is on: `from` and `to` (°C, both included; `null`: open on that side, but not both)
    and `colour` (`#rrggbb`; left out: green). A file without it has no isotherm, and earlier versions of planck
    read such a file as before.

  The unit, the view mode, edges, smoothing and the theme are preferences of the viewer, not of the analysis, so
  they are not saved.
- **`alignment`**: whether the photo alignment fit is used (`auto`), and the shift by hand (`shift`, in photo
  pixels, not thermal ones). `null` for files without a photo alignment.
- **`differences`**: the temperature differences between the measurements, written only when there are any (an
  analysis without them is as before, and an older planck reads it; one with them, an older planck refuses as a key
  it does not know). Each is measurement `a`'s `ofA` less `b`'s `ofB`: `a` and `b` a measurement's place in
  `measurements`, from 0; `ofA` and `ofB` one of `max`, `min`, `mean`, `median`. At most 500.
- **`formulas`**: the custom formulas, in order, written only when there are any (as `differences`). Each has its
  `name` and its `formula`, as `docs/measurements.md` ("Formulas") describes, written with measurements as `m[i]`
  (their place in `measurements`) and formulas as `f[i]` (one above it), so renames change nothing here. Read
  back, a name is checked as one typed in the viewer (but may be a measurement's); a formula that does not read, or
  uses a measurement or formula that is not there, is refused. At most 500.
- **`thresholds`**: the alarm thresholds, in order, written only when there are any (as `differences`). Each has its
  `name`, `above` or `below` (the limit, °C, or in `on`'s unit; exactly one of them), `of` (`max`, `min`, `mean` or
  `median`), `on` (`frsi` or `insideDifference`; left out for the temperature, so an analysis without such an alarm
  reads in planck 0.3) and, when it checks only some measurements, `only` (their places in `measurements`, from 0, each once; left out for every
  measurement), as `docs/measurements.md` ("Alarms") describes. Read back, a name is checked as one typed in the
  viewer; a limit that is not finite or reaches 10⁶ in size, an unknown `on`, a measurement that is not there, or an
  empty `only` is refused. An alarm on fRsi or the difference to the inside air is kept without the climate it needs
  (it says `no climate`). At most 100.
- **`size`**: the field of view (`fov`, degrees) and the object distance (`distance`, metres) given by hand for the
  measurements' size, written only when either is (each left out when it is the file's), as `docs/measurements.md`
  ("Size") describes. Read back, a field of view outside 0–180° (exclusive), a distance below 0 or reaching 10⁶ m,
  or a distance for a file whose distance is one of its parameters (it is in `parameters` then) is refused.
- **`climate`**: the inside air given by hand or taken from a sensor log (`docs/building.md`), its temperature
  (`air`, °C) and relative humidity (`humidity`, %), both always; written only when there is one. Read back, an air
  temperature outside −40 to 50 °C or a humidity not above 0 and at most 100 is refused. The outside air's temperature
  (`outside`, °C) only when one is given; read back, one outside −40 to 50 °C or less than 1 K below the inside air's
  is refused. Where it came from (`from`, as "the sensor log NAME") only when it came from a sensor log; read back,
  one that isn't text of 1 to 300 characters on one line is refused (planck versions from before it refuse an
  analysis with it).
- **`risk`**: when a surface is at risk of mould or condensation (`docs/building.md`): the surface humidity limit
  (`humidity`, %), an fRsi limit (`frsi`, `null` for none) and whether the surfaces at risk are shown (`show`);
  written only with a climate, and only when they are not the defaults (80 %, none, not shown). Read back, each left
  out is the default; a humidity limit outside 50 to 100 %, an fRsi limit not above 0 and below 1, a `show` that isn't
  true or false, or a `risk` without a `climate` is refused.
- **`mask`**: the emissivity mask's regions, in order, written only when there are any. Each has its `name`, `shape`
  (as a measurement's: a box, an ellipse or a polygon) and `parameters` (as a measurement's local ones), as
  `docs/measurements.md` ("Emissivity mask") describes. Read back, each is checked as `mask.add` checks it: a name
  unique among the regions, a shape on the image holding a pixel's centre, and parameters in range of which one acts
  on the file (a file of finished temperatures has no mask). At most 100.
- **`emissivityImage`**: the emissivity image (`docs/measurements.md`, "Emissivity image"), written only when there
  is one: `name` (the file it was imported from, for people; never read again), `width` and `height` (the image's),
  and `values`, each pixel's emissivity row by row from the top as a 32-bit float, little-endian (`NaN` where the
  image's is taken), the whole compressed with zlib (RFC 1950) and written in base64 (RFC 4648, with padding). The
  analysis holds it whole, so it reopens on another machine without the file it came from. Read back, it is checked
  as an import is: the image's size, values that are `NaN`, 0 (taken as `NaN`) or from 0.01 to 1, at least one pixel
  with one, and a radiometric file; anything else, or values that don't unpack to exactly one per pixel, is refused.

- **`notes`**: notes about the image (text, at most 10,000 characters), written only when there are any.
- **`report`**: the report page's layout (`paper`, `orientation`, `blocks`), written only when it is not the
  built-in one, as `docs/report.md` describes. Read back, a block that is not on the page, of an unknown kind, or
  with an option its kind does not take is refused.
- **`compare`**: the comparison kept with the analysis (`compare.keep`, `docs/compare.md`, "Keeping a pair"),
  written only when one is kept: `file`, the file compared, relative to the file shown's folder with `/` where it can
  be, else absolute (in a browser, its name); `fingerprint`, its image's, as `file.fingerprint` is the file shown's;
  `registration`, how the object lies in it (`dx` and `dy` moved right and down in its pixels, `angle` turned
  clockwise in degrees, `scale`), or `null` for none; and `difference`, whether the difference shows. Opening the
  file compares it again as kept. A file that is gone, or holds another image, is not compared, which the status
  says; the analysis is applied all the same and keeps the pair. Read back, a registration `compare.registration`
  refuses (a scale not above 0, a value not finite) is refused. Older versions of planck refuse an analysis with
  `compare` as an unknown key.

Refused: any other key; a value of the wrong type (`savedBy` and `file.name` are text, `camera` is `true`); a
coordinate or shift that is not finite or reaches 10⁹; a temperature (`low`, `high`, `breaks`, `below`, `above`, the isotherm's `from` and `to`) that
is not finite or reaches 10⁶ °C; parameters that `params.set` or `measure.setParameters` refuses; a sidecar over 16 MiB, or a sidecar that is no
plain file (a pipe, a device). A refusal quotes at most 40 characters of any text or value from the sidecar (a
parameter's number is shown as `params.set` shows it). A later version that changes the meaning of a key gets a new
`version`. This planck refuses a version it does not know, rather than guessing.
