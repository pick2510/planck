# File formats and where the knowledge comes from

planck is a clean-room implementation: every fact below comes from public documentation, from physics, or from
our own camera files. Each fact names its source:

- **[tags]**: the ExifTool FLIR tag documentation, <https://exiftool.org/TagNames/FLIR.html> (page revision of
  2025-03-24). Only the documentation page, not ExifTool's source.
- **[corpus]**: inspection of the maintainer's own FLIR Edge Pro files (not committed; they hold GPS positions).
  Where noted, results were checked against `exiftool` run as a separate program on the same files.
- **[physics]**: published radiometry, see below.

Anything only partly confirmed says so.

## Radiometric JPEG

A normal JPEG whose APP1 segments starting with `FLIR\0` carry pieces of an FFF container. Each segment payload:
`FLIR\0`, one byte (1), the piece number, the number of the last piece, then the data. Pieces are joined in
piece-number order. Reading stops at the first SOS or EOI marker. [tags] (segment name), [corpus] (header bytes)

## FFF container

| Bytes  | Contents                                                                    |
|--------|-----------------------------------------------------------------------------|
| 0–3    | `FFF\0`                                                                      |
| 4–19   | creator text [tags: `CreatorSoftware` at 4]                                  |
| 20–23  | version (100–999 when read in the container's byte order: big-endian in all known files) [corpus] |
| 24–27  | byte offset of the record index [corpus]                                     |
| 28–31  | number of index entries [corpus]                                             |

Index entries are 32 bytes: record type (u16), subtype (u16), version (u32), id (u32), data offset (u32), data
length (u32), … [corpus]. Record types [tags]: `0x01` raw data, `0x0e` embedded image, `0x20` camera info,
`0x21` measurement info, `0x22` palette info, `0x2a` PiP, `0x2b` GPS info.

Each record starts with a small number (1, 2 or 3 in known files) in the record's own byte order, so its first
byte is non-zero in little-endian records. [corpus] All records in known files are little-endian.

### Raw data (`0x01`) and embedded image (`0x0e`)

Width at 16-bit word 1, height at word 2, image data from byte 32 [tags: word indices 1, 2, 16]. The raw image is
either 16-bit values or a 16-bit grayscale PNG whose samples are byte-swapped [tags: "most FLIR cameras using the
PNG format seem to write the 16-bit raw image data in the wrong byte order"]. The embedded photo is a JPEG (or
PNG) [tags].

### Camera info (`0x20`)

Byte offsets [tags]: emissivity 32, object distance 36, reflected apparent temperature 40, atmospheric
temperature 44, IR window temperature 48, IR window transmission 52, relative humidity 60, Planck R1 88, B 92,
F 96, atmospheric transmission α1 112, α2 116, β1 120, β2 124, X 128, camera range max 144, min 148, camera model
212, part number 244, serial number 260, software 276, lens model 368, field of view 436, Planck O 776, Planck R2
780, capture time 900.

Types and units [corpus, checked against exiftool]: values are 32-bit floats except Planck O (32-bit signed
integer) and the texts (NUL-terminated ASCII, 32 or 16 bytes). Temperatures are in kelvin; distance in metres;
humidity a fraction (some cameras may store percent, so values above 1 are divided by 100). Capture time: Unix
seconds (u32), milliseconds (u32), then the time zone as minutes *behind* UTC (i16): −60 means UTC+01:00.

### Measurement info (`0x21`)

The documentation names the tool types (1 spot, 2 area, 3 ellipse, 4 line, 5 end point, 6 alarm, 7 unused,
8 difference) and their parameters (spot `X,Y`; area `X1,Y1,W,H`; ellipse `XC,YC,X1,Y1,X2,Y2`; line
`X1,Y1,X2,Y2`) but not the binary layout [tags]. The layout below comes from [corpus]:

- Record header: u16 (1), u16 header length (12); tools start at the header length.
- Each tool: 36 bytes, then its parameters (16-bit signed, thermal pixels), then its label (NUL-padded text).
  In the tool: u16 at 0 is non-zero for a tool that is shown; u16 at 4 is the parameter length in bytes; u16 at
  6 the label length; u16 at 12 the tool type.
- Our Edge Pro files hold one shown spot (label `1`) and one hidden full-frame area; exiftool reports only the
  spot, which matches "shown" for the first field.

**Partly confirmed:** spots match exiftool exactly. Areas, ellipses and lines follow the documented parameter
order but no file with them was available. For ellipses planck uses `X1,Y1,X2,Y2` as the bounding box.

### Palette info (`0x22`)

Byte offsets [tags]: number of colours 0, palette name 80, colours from 112 as Y, Cr, Cb byte triples. planck
converts them with the full-range JFIF (ITU-R BT.601) equations. [corpus]: 224 colours, name `rainbow`; the
converted ramp runs from dark blue to white as expected.

### PiP (`0x2a`)

16-bit word indices [tags]: `Real2IR` 0 (a 32-bit float over words 0–1 [corpus]), offset X 2, offset Y 3, crop
X1 4, X2 5, Y1 6, Y2 7 [tags]. The crop end is inclusive: a full 480×640 frame is stored as 0..479 × 0..639
[corpus].

How these place the thermal image on the photo was worked out on [corpus], by scoring how well the edges of both
images agree (see `align.rs`):

- `Real2IR` is the photo's field of view divided by the thermal one: the thermal image is
  `photo width / Real2IR` photo pixels wide.
- The offsets are in **photo pixels**, from the photo's centre to the thermal image's centre. Of three readings
  (photo pixels, thermal pixels, no offset), photo pixels agreed best on most of the 20 files, and it lies
  within a few pixels of the automatic fit's average.
- **Unconfirmed:** cameras whose crop is smaller than the frame (the inset shows part of the thermal image).
  planck assumes the geometry describes the whole frame and the crop only limits what is shown.

### GPS info (`0x2b`)

Byte offsets [tags]: valid flag 0 (u32, 1 = valid), latitude reference 8 (`N`/`S`), longitude reference 10
(`E`/`W`), latitude 16, longitude 24, altitude 32. Latitude and longitude are 64-bit floats in degrees, altitude a
32-bit float in metres [corpus, checked against exiftool]. Position 0,0 is treated as "no fix".

## From raw values to temperatures

[physics] A radiometric camera's raw value is linear in the radiation reaching the detector. The camera stores a
fitted calibration (Planck R1, R2, B, F, O) that maps black-body temperature T (kelvin) to raw value:

    W(T) = R1 / (R2 · (exp(B / T) − F)) − O

The measured signal combines the object, the reflected surroundings and the air:
`S = ε·τ·W_obj + (1−ε)·τ·W_refl + (1−τ)·W_atm`, the standard measurement equation of infrared thermography.
planck extends it with an external IR window (transmission w, temperature T_win) between two air paths, each with
transmission √τ(d) so that without a window (w = 1) the equation above is unchanged. It solves for W_obj and
inverts W(T). See `radiometry.rs`.

Atmospheric transmission uses the two-band model whose coefficients (X, α1, α2, β1, β2) the camera stores [tags]:
`τ(d) = X·exp(−√d·(α1 + β1·√h)) + (1−X)·exp(−√d·(α2 + β2·√h))`, with `h` the water-vapour content from humidity
and air temperature. **Not checked against a primary camera-maker document.** Size of the effect in our files
(object about 5 °C, air set to 20 °C): 5.1 °C at 0 m, 4.9 °C at 1 m, 4.6 °C at 10 m.

## Plain thermal data

- **TIFF:** one sample per pixel. Floating-point samples are °C; 16-bit integer samples are centikelvin. planck
  writes 32-bit float °C, with NaN where there is no temperature.
- **PNG:** 16-bit grayscale in centikelvin (`value / 100 − 273.15` °C; 0.01 K steps up to 382.2 °C). 0 means
  "no temperature".

These are planck's own conventions, documented here so other tools can read the files.
