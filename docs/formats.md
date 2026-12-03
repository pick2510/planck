# File formats and where the knowledge comes from

planck is a clean-room implementation: every fact below comes from public documentation, from physics, or from
our own camera files. Each fact names its source:

- **[tags]**: the ExifTool FLIR tag documentation, <https://exiftool.org/TagNames/FLIR.html> (page revision of
  2025-03-24). Only the documentation page, not ExifTool's source.
- **[corpus]**: inspection of the maintainer's own FLIR Edge Pro files (not committed; they hold GPS positions).
  Where noted, results were checked against `exiftool` run as a separate program on the same files.
- **[physics]**: published radiometry, see below.
- **[irb-own]**: the maintainer's own InfraTec VarioSCAN hr files (not committed), with temperatures read in
  InfraTec's IRBIS 2.2 viewer as a reference: 8 measurement points and the viewer's colour-scale exports.
- **[irb-samples]**: the 24 example `.irb` files installed with IRBIS 2.2 (InfraTec's, inspected locally, not
  committed), used to tell fixed fields from per-file ones.
- **[irb-notes]**: the prose format notes in `docs/` of <https://github.com/jonathanschilling/irb> (Apache-2.0),
  read for the file header and block index only. Not its source code.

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

## InfraTec IRB

Files written by VarioSCAN cameras and by IRBIS of that generation. All numbers little-endian.

| Bytes        | Contents                                                                        |
|--------------|---------------------------------------------------------------------------------|
| 0–4          | `FF 'I' 'R' 'B' 00` [irb-notes, irb-own]                                         |
| 5–20         | text: the program or camera that wrote the file [irb-notes, irb-own]             |
| 0x19         | u32: offset of the block index (64 in every file) [irb-notes, irb-own]           |
| 0x1d         | u32: number of index entries [irb-notes, irb-own]                                |

Index entries are 32 bytes: kind (i32), two small numbers, offset (u32 at 12), size (u32 at 16) [irb-notes,
irb-own]. Kind 1 is the thermal image, kind 2 a preview. Some files list stale entries after the real ones
[irb-samples]; planck uses the first kind-1 entry. In camera files the entry's size covers header and pixels; in
the samples it covers only the header, the pixels follow it anyway [irb-samples].

The image block is a 744-byte header, then one 16-bit raw value per pixel, row by row from the top left [irb-own;
the pixels form the recognisable scene, and IRBIS's point coordinates count from 0 at the top left]. Header fields
used [irb-own, irb-samples]:

| Offset | Type    | Contents                                                                         |
|--------|---------|----------------------------------------------------------------------------------|
| 0      | u16     | bytes per pixel (2; 1 in the preview)                                            |
| 2      | u16     | compressed flag. IRBIS saves compressed images; the scheme is not known, planck refuses them |
| 4, 6   | u16     | width, height                                                                    |
| 24     | f32     | emissivity                                                                       |
| 28     | f32     | object distance, m (0.2 to 100 in the files seen)                                |
| 32     | f32     | reflected temperature, K (confirmed by the fit below)                            |
| 40     | f32     | a second temperature, K; probably the air. Not used                              |
| 48, 52 | f32     | 12 and 4 (long-wave), 4.5 and 3 (short-wave); 48 is the calibration wavelength |
| 68     | 5 × 2 f32 | calibration table: raw value and black-body temperature (K); unused points are 0 |
| 252    | text    | camera model                                                                     |
| 500    | text    | measuring range, e.g. `B1:-40..100` (°C)                                         |

Not used yet: an OLE date at 640 (the capture time, without a time zone; IRBIS shows the same), a calibration file
name at 580 and owner text at 654.

**Temperatures** [irb-own]. Raw values are linear in single-wavelength spectral radiance at λ = the value at offset
48 (12 µm) between neighbouring table points, i.e. `W(T) = 1 / (exp(c₂ / (λ·T)) − 1)` with `c₂ = 14 387.77 µm·K`
[physics]. Emissivity and the reflected temperature enter through the measurement equation in those radiance units,
without atmospheric correction. Raw values outside the table's first and last points get no temperature (the table
says nothing there; how IRBIS treats them is not known). Checked against 8 IRBIS measurement points on one file (ε
0.9 and 1.0, 0.0 to 20.5 °C, distance 100 m): all 8 agree after rounding to IRBIS's 0.1 °C. What the data pins down:
the point with ε = 1 alone fixes λ between 11.0 and 12.2 µm; with λ = 12 µm only reflected temperatures between
293.65 and 293.80 K reproduce all 8 values (the header holds 293.65 K). Rejected for the same points: linear
interpolation in temperature (errors up to 0.8 °C) and interpolation in T³ (three points off by 0.1 °C). **Not
checked:** short-wave files, temperatures outside 0 to 21 °C, and whether IRBIS ever applies an atmospheric
correction.

## Plain thermal data

- **TIFF:** one sample per pixel. Floating-point samples are °C; 16-bit integer samples are centikelvin. planck
  writes 32-bit float °C, with NaN where there is no temperature.
- **PNG:** 16-bit grayscale in centikelvin (`value / 100 − 273.15` °C; 0.01 K steps up to 382.2 °C). 0 means
  "no temperature".

These are planck's own conventions, documented here so other tools can read the files.
