# Panoramas

planck joins thermograms shot from one standpoint, turning the camera between shots, into one panorama whose
pixels are still temperatures. It uses only what every format gives: the temperatures and the horizontal field of
view. So it works for frames of any camera, and frames of different cameras or sizes can be mixed.

```sh
planck-cli stitch SR002012.BMT SR002013.BMT … -o panorama.tif      # the report as text (--json: as JSON)
planck-cli stitch frame*.tif -o panorama.tif --fov 30                # frames that don't record their field of view
```

In the viewer: Export › Panorama… (or File › Panorama…) opens a window listing the open file's folder (in the browser,
the files given together), each with a small picture. Tick the frames (This burst ticks the open file and the files
beside it each shot within 90 s of the one before, by the capture times the files record, else, on the desktop, by
when they were written, which a copy that doesn't keep the files' times makes nearly the same for all; All ticks every
file), give the field of view where the files don't record it, and the least overlap; Stitch… asks where to save the
panorama and stitches it in the background (Stop stops it), and the window then shows what stitching found: the
panorama's size and span, the frames placed and left out, and the notes. In the browser, Stitch and download stitches
at once (the page waits), downloads the panorama as `FIRST-panorama.tif` (the bytes the desktop writes) and adds it to
the files given, where it opens as on the desktop (not over changes not saved).

For scripts and agents it is also the command `stitch.run` (`paths`: the frames, `path`: the panorama, `fov`,
`minOverlap`, `refineFov`, `distortion`, `estimateDistortion`), which runs in the background and is stopped by `stitch.stop` (one stitching at a time: a stopped one
must finish before another starts, which takes a moment). When done, the panorama opens in place of the open file,
unless that has changes not saved, a project is open, or another file was opened since stitching started or is
being opened (the status then says so; a file only closed meanwhile doesn't count). It isn't written over a file that appeared or changed at its path while
stitching ran (one of the frames moved there, say), nor at all if a frame was moved or deleted meanwhile: stitch
again to replace that. While a file is being opened, a panorama that would replace a file waits for that open to
end (it may be that very file, which is then the open one and not written over); an open that hangs (a file on a
network share that doesn't answer) holds it until stopped (`file.stopSearch`). What opens is the panorama as written (not the file read back: one put at its path just
after isn't taken for it). Over MCP, the tool `stitch_report` gives what the CLI's `--json` prints, and the outcome of stitching that
ends during a later call is told as that stitching's, not as the call's.

## What it needs

- **One standpoint.** The camera turns about itself, by hand or on a tripod head; it doesn't move between shots.
  Near objects then stay in place against far ones. When it moves, they shift (parallax), the frames cannot all
  agree, and frames that don't fit are left out, or, rarely, placed where something similar is.
- **The field of view.** The frames' horizontal field of view in degrees, from the file (FLIR's and the testo
  883's record it) or given (`--fov`, the command's `fov`), which then counts for every frame. It must lie between
  1° and 170°. A frame without one is refused with the reason.

  For frames shot all the way round, the field of view can be **refined from the circle** (`--refine-fov`, the
  command's `refineFov`, the window's Refine it from a full circle): starting from the one given (or the one the files
  share), the turns between frames round the circle must add up to 360°; they add up to less when the field of view
  used is too narrow, to more when it is too wide. planck stitches again at the field of view scaled by 360° over what
  they added up to, until it changes by less than 0.02° (at most five stitchings), and the report says what it found
  (`fov_refined`: `given_deg`, `found_deg`, and `turning_deg`, what the turns added up to with the one given) and
  every frame is placed with it. For that the last frame given is also matched with the first, from scratch, and the
  turns are added up along the frames given one after the other, each about the vertical (so a camera pitched up or
  down counts as it turned): give the frames in the order shot. A field of view counts only when the pair closing the
  circle agrees with the way round at it: the panorama is the last stitching where it did, else the one at the field
  of view started from, with a note saying why. A field of view more than a fifth narrower or a quarter wider than the
  one started from isn't taken (more likely a wrong match than a field of view so far off), and frames that don't
  close a circle are stitched as they are, with a note. Without a distortion corrected, what is found takes up what
  lens distortion makes of the frames' turns too: it is the field of view that closes the circle, not the lens's as
  made.

  **Lens distortion** can be corrected: given (`--distortion`, the command's `distortion`), as the share by which a
  frame's corner lies farther from its centre than a pinhole camera would put it (negative for barrel distortion,
  which draws the corners in; −0.15 to 0.15), or **estimated from the overlaps** (`--estimate-distortion`,
  `estimateDistortion`, the window's Lens: Correct its distortion). Estimating stitches once, then matches the pairs
  kept again at the two finest levels with each distortion tried (every 0.05, then 0.025 either side of the best, then
  the top of the curve through them), and takes the one at which their edges agree best; it takes several times as
  long as a stitching. The report says what it stitched with (`distortion`) and, estimated, how well the pairs agreed
  without and with it (`distortion_fit`: `corner`, `score_without`, `score_with`). One distortion counts for every
  frame: frames from lenses that differ are better stitched apart. Each pixel is still a frame's measured value, taken
  from where the lens put it. The model is a single radial term (the division model): a lens with wavy distortion is
  corrected only in the mean. The field of view stays a pinhole's with the same focal length, as at the frame's
  centre: with barrel distortion the frame sees a little more towards its corners. No file planck reads records a
  lens's distortion, so it isn't taken from the files.
- **Overlap.** Each frame overlaps another by more than the least overlap, 15 % of the smaller frame by default
  (`--min-overlap`, `minOverlap`, 0.02–0.9) plus two points (so a pair barely at the limit, likely a match at the edge
  of the search, doesn't count), and more is safer: a quarter to a third, as a sweep by hand gives.
- **Something to match.** Edges in the temperatures: windows, frames, trees, people. A plain wall or the sky gives
  nothing to match, and frames that see only that are left out.
- **The order shot.** Frames are first matched each with the next in the order given; a burst given in the order it
  was shot (by name, for most cameras) is joined fastest. Frames out of order are then searched for among those
  joined, within a budget of searches (as many as there are frames, and four more): a few frames out of place are
  found, a burst given in random order loses most of its frames.
- Frames at least 8 pixels each way and at most 4 times as wide as tall (or as tall as wide); at most 64 frames,
  holding at most 32 Mi pixels together (counted as each is read, so a batch too large is refused early), and a
  panorama of at most 32 Mi pixels (coarser beyond that). Matching keeps at most 8 Mi cells of the frames' coarse
  copies: beyond that (many very wide frames) the finest copies are left out, and a note says how finely the frames
  were matched. A panorama planck made is not taken as a frame.
- A frame far narrower than the others (one that spans fewer than four cells up or across at the finest detail
  matching uses, which is set by the widest frame and the coarsest pixels; such as a 3° strip beside a 60° frame) is
  refused with the reason: so little of it would match by chance. Leave it out, or stitch it with frames nearer its
  own field of view.

## How

1. **Each frame as a camera.** A pinhole: its focal length in pixels is half the width over the tangent of half
   the field of view, and with a distortion given or estimated, a point `r` from the centre (in units of the focal
   length) shows the direction a pinhole shows at `r / (1 + k·r²)`. Without one (a note says so), at the edges of a
   wide lens, frames meet a pixel or two apart.
2. **Pairs.** For two frames, planck searches every turn (right–left, up–down) that leaves them overlapping, on the
   coarsest copy both have (a narrow frame has none of the coarsest), in at most 160 steps each way, and refines the
   best few on finer copies, with a roll: as much as turning about the vertical gives a camera pitched up to 45°
   (the turn times the tangent of the pitch), and 5° more. Frames are compared by their edges, not their
   temperatures: the strength of the temperature gradient, without its sign, so frames whose readings differ by an
   offset or whose range differs still match. The match's score is the normalised correlation of the edges where
   they overlap; the overlap is measured as an angle, a share of the smaller frame, from both frames' sides (so it
   is the same whichever is given first), as far as their cells' centres reach.
3. **Which pairs count.** A pair is kept when its score is at least 0.4, it overlaps by the least overlap plus two
   points, no other turn matched nearly as well (the runner-up, compared with the best on the same level, at most
   85 % of its score and behind it by 0.11 at least: else a repeating facade, or a weak match among many as good, could join anywhere), and the temperatures it puts side by side differ by a median of at most 8 K.
4. **Closing loops.** Once placed, frames predicted to overlap by half the least overlap or more, side by side, one
   above the other or corner to corner (the last and the first of a full circle), are matched too, from where they
   are predicted; where that fails (drift along a long chain), searched for from scratch, within a budget of its own
   (as many searches as there are frames, and four more: frames that match nothing don't use up what closing a loop
   needs). A pair that closes a loop must agree with the way round it, within
   1° or two pixels plus 4 % of the turning along that way (drift adds up): else it is dropped, being more likely a
   false match than the many it contradicts.
5. **Placing.** The frames' rotations are averaged so that every kept pair agrees as well as it can, then levelled:
   the camera's horizontal axis stays level as it turns about the vertical, however it is pitched, so the vertical
   is the axis the frames' horizontal axes are all nearly square to (for a sweep of some 40° or more; for a
   narrower one, the frames' mean "up"). The largest group of joined frames is placed; frames joined to none of
   it are left out and named.
6. **The image.** An equirectangular grid (longitude across, latitude down) with the finest frame's pixel angle. A
   full circle when the frames cover every direction round, else cut where the widest gap lies.

## Each pixel is a reading

Where frames overlap, each pixel takes the value of the frame whose **centre is nearest** that direction, from
that frame's **nearest pixel**: nothing is averaged or interpolated, so every pixel holds a temperature some frame
measured, as its camera computed it (with that frame's emissivity and other parameters). Pixels no frame sees have
no temperature.

Overlapping frames rarely measure exactly alike: the scene changes between shots (sun, people, a heater), and
uncooled cameras drift, between shots and towards a frame's edges. planck compares each kept pair where both
measured: the median, 95th percentile and largest difference. A median over 1 K gets a note naming both frames,
and frames read with different emissivities get one too. The seams between frames then show as steps; their
values are still each frame's own.

## The file

The panorama is saved as planck's 32-bit float °C TIFF (`docs/formats.md`). Its ImageDescription holds what it
was made from, as lines of ASCII text:

```text
planck panorama
frames: 20
degrees per pixel: 0.046875
span: 360 x 41.1 degrees
full circle: yes
frame: SR002012.BMT	sha256 3f…	yaw 0.0000	pitch 1.2300	roll -0.4100	fov 30.0000
…
left out: SR002031.BMT
```

Each frame's line gives its name, the SHA-256 of its file (`unknown` when not read from one), and where it was
placed: yaw counted right from the panorama's first column (0–360°), pitch up, roll with the camera turned
clockwise (as seen from behind it), and its field of view, all in degrees. Fields are separated by a tab; a name's
`%`, tab and other control characters and anything not ASCII are written as `%XX`, one per UTF-8 byte.

A second page, as large as the first, one byte a pixel, with the ImageDescription `planck panorama frames`, holds
which frame measured each pixel: its number among the frames placed, in the order of the `frame:` lines, from 0, and
255 where no frame did. Programs that read one page take the temperatures. A second page that doesn't fit (another
size, a number past the frames listed) is passed over: the panorama then shows no seams.

planck opens such a TIFF as a thermogram, with a note saying which frames it was stitched from, its span and how its
pixels were chosen. In the viewer, the Image card's Seams draws where the frames meet (`ui.seams`), and the reading
under the pointer names the frame the pixel came from (the switch is off, saying why, for a panorama saved before its
frames were kept); `planck-cli at` names it too (`panorama_frame` with `--json`), and over MCP, `inspect` lists the
frames (`panorama_frames`) and `temperature_at` names a pixel's (`panorama_frame`). A frames page cut up so finely
that its seams would be more than 65 536 runs shows them taken every few more pixels. It has no field of view: its
pixels are angles of an equirectangular grid, not a lens's, so sizes (`docs/measurements.md`, Size) aren't measured on
it. A record longer than 1 MiB is not read. Other programs read the temperatures and ignore the text. Its temperatures
exported as a TIFF keep the record, so the export is still a panorama to planck; exported as a PNG or CSV they are
only pixels, which planck can't tell from a camera's: don't measure sizes on those.

## Limits

- **Parallax.** A camera that moves between shots (handheld, walking) leaves near and far objects at different
  places in each frame. Frames whose near objects dominate are left out; in a scene with much parallax, a frame can
  still be placed where something similar is. Check the panorama by eye, and the report's left-out frames.
- **Lens distortion** isn't corrected unless given or estimated: lines bend a little at the frames' edges, and
  frames meet a pixel or two apart there. Estimating needs overlaps with edges towards the frames' corners.
- **A flat facade walked along** (a mosaic) is not a panorama: the camera moves. Not supported yet.
- **The field of view** is taken as given unless refined from a full circle (`--refine-fov`); a wrong one shows as frames that fit their neighbours but not the loop.
