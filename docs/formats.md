# File formats and where the knowledge comes from

planck is a clean-room implementation: every fact below comes from public documentation, from physics, or from
the maintainer's own camera files. Each fact names its source:

- **[tags]**: the ExifTool FLIR tag documentation, <https://exiftool.org/TagNames/FLIR.html> (page revision of
  2025-03-24). Only the documentation page, not ExifTool's source.
- **[corpus]**: inspection of the maintainer's own FLIR Edge Pro files (not committed; they hold GPS positions).
  Where noted, results were checked against `exiftool` run as a separate program on the same files.
- **[physics]**: published radiometry, see below.
- **[irb-own]**: the maintainer's own InfraTec VarioSCAN hr files (not committed), with temperatures read in
  InfraTec's IRBIS 2.2 viewer as a reference: 8 measurement points and the viewer's colour-scale exports.
- **[irb-samples]**: the 24 example `.irb` files installed with IRBIS 2.2 (InfraTec's, inspected locally, not
  committed), used to tell fixed fields from per-file ones.
- **[testo-sample]**: Testo's own sample reader, <https://github.com/testo/read_bmt> (commit `268ef7e`,
  2026-04-16; no licence, so read as documentation only and nothing copied).
- **[bmt-own]**: the maintainer's own testo 883 files (not committed), normal and super-resolution.
- **[bmt-881]**: 126 testo 881-3 files of the Australian Antarctic Data Centre's dataset *Infrared building
  surface temperature, collected in the field with a thermal imaging camera* (Verghese and Crossin, 2018,
  [doi:10.4225/15/551B6834796C1](https://doi.org/10.4225/15/551B6834796C1), CC BY 4.0; not committed), indoors and
  outdoors in Antarctica, 2015.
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
- The maintainer's Edge Pro files hold one shown spot (label `1`) and one hidden full-frame area; exiftool reports only the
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

How these place the thermal image on the photo was determined from [corpus], by scoring how well the edges of both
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

The equations, their sources, their bounds and how they are verified: [radiometry.md](radiometry.md). In short:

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
and air temperature. Printed in Aubrecht et al. 2016, eq. 6 and 7 (see
[radiometry.md](radiometry.md)); the camera maker does not publish the model (Minkina and Dudzik 2009, eq. 3.15),
so it is not confirmed for a given camera. Size of the effect in the maintainer's files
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
the samples it covers only the header, although the pixels still follow it [irb-samples].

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

## Testo BMT

Files from testo 865/868/871/872/883 cameras [testo-sample]; the testo 881 writes an older layout (below). In order
[testo-sample, bmt-own]:

1. A JPEG preview (320 × 240, coloured with the camera palette over its display range). Ordinary JPEG readers show
   it; planck opens the file as BMT only when the JPEG carries no FLIR data.
2. A header such as `<ToFo version="1.0.1"><xml size="8090"/><data size="1395977" endianness="little"/></ToFo>`.
3. The schema: `xml size` bytes of XML, counted from the line break after the header. `<group name="…">` elements
   nest; `<item name="…" type="…" size="…"/>` elements are the fields.
4. One separator byte, then the data block: every field's bytes one after another, in schema order and the
   header's byte order. Bytes after it are not used (13 in the testo 883 files [bmt-own], none in Testo's sample
   file [testo-sample]).

Field types [testo-sample, bmt-own]: `bool` (1 byte), `float` (f32), `uint8`…`uint64`, `vecuint8` (u32 length,
then the bytes), `Temperature<MarkedFloat>` (f32 kelvin), `cvpoint` (two i32), `Version` (three u32), `vecfloat`,
`cvmat` (six i32 — dimensions, rows, columns, depth, channels, bytes per element — then the values row by row).
From [bmt-own] alone (the sample reads these differently or not at all): `string` is laid out like `vecuint8`
(the sample keeps the text after the last NUL of the field); `cvrect` is x, y, width, height as i32 (the
883's centre box is 80, 60, 160, 120 on a 320 × 240 image). The sample says the low three bits of a
`MarkedFloat` can mark the value as under-/over-range or invalid, but calls the coding unclear; planck ignores
these bits (they change a value near room temperature by less than 0.001 K).

Fields used (paths below the root group). All names appear in the testo 883 files [bmt-own]; Testo's sample file
(a testo 872) lacks `ActiveLens`, `MeasPoint1`–`5` and `ProtectiveGlass` [testo-sample]. Testo's sample code
treats only `Ir`, `Vis` and `Colors` specially and decodes the other fields by type without saying what they mean;
their meaning comes from their names and from checking their values in [bmt-own], as the last column says.

| Field                                    | Use                                                  | Source |
|------------------------------------------|------------------------------------------------------|--------|
| `Images/Ir` (cvmat, depth 2 = 16-bit unsigned) | thermal image; super-resolution files hold 640 × 480 | [testo-sample]; size [bmt-own] |
| `Images/Vis` (vecuint8)                  | the visible-light photo, a JPEG (2592 × 1944 on a testo 883) | [testo-sample]; size [bmt-own] |
| `Palette/Colors` (vecuint8)              | colours as RGB bytes, cold to hot (9 for the 883's Hotcold, 120 for the sample's Ironbow) | [testo-sample]; order [bmt-own]: blue first, red last; the preview's cold areas are blue |
| `Palette/ActivePalette`                  | palette name                                         | [bmt-own]: `Hotcold`, whose colours match the preview |
| `DeviceInfo/DeviceName`, `Serial`, `DeviceInfo/FirmwareVersion` | camera model, serial number, firmware | [bmt-own]: `testo 883`, a serial number, `1.1.14`; not compared with the camera |
| `ActiveLens/FovHorizontal` (uint16)      | horizontal field of view, degrees (30 in the files); places the photo on a testo 883 (below) | [bmt-own] |
| `ActiveMeasRange/Bottom`, `…/Top`        | the camera's measuring range                         | [bmt-own]: −30 to 100 °C; not compared with the camera |
| `MeasPoints/<name>/Position`, `…/Visible` | spots (centre, hot, cold, points 1–5), shown ones only | [bmt-own]: the hot and cold spots sit on the image's maximum and minimum |
| `MeasAreas/CenterArea/Rect`, `…/Visible` | the centre box                                       | [bmt-own]: 80, 60, 160, 120 on a 320 × 240 image |
| `Environment/EmissivityValue`, `Environment/ReflectedTemperature`, `ProtectiveGlass/*` | shown as information | [bmt-own]: 0.95, 20 °C and 95 % in the files; not compared with the camera |

The camera's preview blends smoothly between the palette colours [bmt-own], so planck does too.

**Photo alignment** [bmt-own]. No field says where the thermal image lies on the photo, so for the overlay and the
edges planck uses a placement it fitted on testo 883 files: planck's edge search (`align.rs`), started at every ratio
from 0.6 to 2.2 and centred, settled on the same placement in 28 of 32 files, and started from that placement it
found, over 221 files of two days outdoors (normal and super-resolution; 169 with an edge agreement above 0.15), a
photo 1.94 times as wide as the thermal image (quartiles 1.93–1.96) whose centre lies 31 photo pixels right of and 42
below the photo's centre (quartiles 28–35 and 35–48) on the 2592 × 1944 photo. planck takes these for every testo 883
file whose photo can be read and has that shape and whose `FovHorizontal` is recorded and between 1° and 120° (offsets
scaled with its size), with the ratio following the lens: `0.5198 / tan(FovHorizontal / 2)` (0.5198 = 1.94 · tan 15°:
a photo field of view of about 55°); only the 30° lens was checked. The parallax correction refines the placement per
file as for FLIR files. Other models of this layout get no alignment, and so no overlay or edges; for the testo 881's
older layout see below.

**Temperatures** [testo-sample]: `T = −101 °C + value × 1102 / 65535`, i.e. 0 → −101 °C and 65535 → 1001 °C. The
values are the temperatures the camera shows, with its emissivity and reflected temperature already applied
[bmt-own, from the preview check below]; planck cannot recompute them with other parameters
(`Recompute/RecomputeCoeffs` probably serves that, its meaning is not known). The sample reads the values as signed
16-bit numbers although its comment says unsigned; planck reads them unsigned, which covers the stated range.
Checked [bmt-own]: the camera's hot and cold spots sit on the image's maximum and minimum; and reading the colours
of the camera's own preview back through its palette and display range (`Scaling/TempMin`, `…/TempMax`) gives the
same temperatures to within 0.2 K (40–45 °C scene).

**Settings changed later** [bmt-own: copies of one file saved by Testo's PC software IRSoft with other emissivity,
reflected temperature, air temperature and humidity]. The camera writes emissivity and reflected temperature twice,
in `Environment/EmissivityValue`, `…/ReflectedTemperature` and equal `…/EmissivityValueOriginal`,
`…/ReflectedTemperatureOriginal`. The PC software leaves `Images/Ir` unchanged byte for byte, overwrites only the plain
fields, rewrites `Environment/Temperature` and `…/Humidity` without keeping originals, adds per-pixel
`EmissivityMatrix` and `ReflectedTemperatureMatrix` (32-bit float matrices) and a `WAS_SAVED_BY_IRSOFT` field, and
recomputes temperatures only for display. planck therefore names the original values as the ones the temperatures
were computed with, and for files saved again by the PC software says so and names what changed.

Not used yet: `FileInfo/DateTime` (seconds since 1970 of the camera's local time, without a time zone).

### Older layout (testo 881)

A file of an older layout with the same extension [bmt-881]. Everything below is from inspecting those files; Testo's
sample reader does not read it. Little-endian throughout.

1. A BMP preview: 320 × 240, 16 bits per pixel (5 bits each of red, green and blue, BMP's default for 16 bits),
   rows bottom to top, coloured with the camera palette. The BMP header's file size is that of the whole file, so
   the records start where the preview's pixels end (pixel offset + rows of `width × 2` bytes padded to 4).
2. Records to the end of the file, each a `u32` tag, a `u32` length and that many bytes. The files hold, in this
   order:

| Tag | Length | Contents | Used |
|---|---|---|---|
| 7 | 36 | 4 bytes (the same in every file; perhaps a serial number), then the camera's name as UTF-16 up to a NUL: `testo 881-3` | the name; a name starting with `testo` tells the layout from an ordinary BMP |
| 6 | 8 | a Windows FILETIME (100 ns steps since 1601): 2015-02-05 to 02-22, as the dataset was taken; the time zone is not known | not yet |
| 2 | 614 454 | the visible-light photo: a BMP like the preview, 640 × 480 | shown as the photo, with the overlay and edges (below) |
| 11, 8, 10 | 6, 17, 24 | not known. Record 10 holds four `u16` (60, 45, 40, 30 in every file: a box in the middle of a 160 × 120 image) and two points (`u16` x, y, `f32` °C) that in most files are the box's coldest and warmest pixels; it is not drawn on the preview, so planck shows no measurement | no |
| 0 | 58 | parameters, below | the range and the image size |
| 1 | 76 800 | the thermal image: `f32` °C per pixel, rows top to bottom | the temperatures |

Record 0 (byte offsets): at 17 and 21 the measuring range as `f32` °C (−20 and 100 in every file); at 38 and 40 the
thermal image's width and height as `u16` (160, 120); at 42 the image's maximum (`f32` °C, then its x and y as
`u16`) and at 50 its minimum likewise. The other bytes are the same in every file: a 6 at 0; `f32` 20, 10 at 1 and 5;
`u32` 132, 132 at 9 and 13; a 0 at 25; `f32` 20.61, 28.26 and 0.92 at 26, 30 and 34. The 0.92 may be the
emissivity and one of the others the reflected temperature, but with every file alike that can't be told, so planck
names none of them.

**Temperatures.** The values are the temperatures the camera showed: the preview shows the same picture, and the
camera's maximum and minimum in record 0 sit on the image's in files within the range. A pixel outside the range
holds the bits `0x00000082` (a denormal close to 0) instead [bmt-881: 45 112 pixels in 19 of the 21 cold outdoor
files whose record-0 minimum lies below −20 °C; in those 19 the image's valid values stop near −22 °C, and no other
denormal or non-finite value occurs in any file]. planck reads such a pixel as no temperature and says how many
there are; any other denormal or non-finite value likewise, counted apart as no valid temperature. As for the newer
layout, planck cannot recompute the temperatures with other parameters.

**Photo alignment** [bmt-881]. No record is known to say where the thermal image lies on the photo, so planck uses a
placement it fitted as for the testo 883: its edge search (`align.rs`), started at every ratio from 0.6 to 2.2 and
centred, settled in 87 of 126 files on a photo 0.95–1.12 times as wide as the thermal image (quartiles 1.02–1.07);
started from there, it found over the 123 files with an edge agreement above 0.15 a photo 1.03 times as wide
(quartiles 1.01–1.06) whose centre lies 23 photo pixels left of and 8 below the photo's centre (quartiles 17–30 left
and 2–17 below) on the 640 × 480 photo. planck takes these for every file whose camera's name starts with `testo 881`
and whose photo can be read and is 4:3 (offsets scaled with its size); the files have no field naming the lens, and
only the dataset's lens was checked. The parallax correction refines the placement per file as for FLIR files.

## Plain thermal data

- **TIFF:** one sample per pixel. Floating-point samples are °C; 16-bit integer samples are centikelvin. planck
  writes 32-bit float °C, with NaN where there is no temperature.
- **PNG:** 16-bit grayscale in centikelvin (`value / 100 − 273.15` °C; 0.01 K steps up to 382.2 °C). 0 means
  "no temperature".
- **CSV** (written, not opened as a thermogram): text in °C, one image row per line from the top, no header,
  lines ending in `\n`. The values are separated by `,` with a decimal point (the default), by `;` with a decimal
  comma, or by a tab with a decimal point (`planck-cli export --separator comma|semicolon|tab`, the command's
  `"separator"`, the viewer's Separator box beside CSV); in an image one pixel wide, a value with a decimal comma is
  quoted (`"12,5"`), so that its comma is not read as a separator. Each value is the shortest decimal that reads back as the
  same 32-bit float, so the file holds the temperatures exactly; `NaN` is a pixel without a temperature (an empty
  field would make a first row without temperatures look like a header). `planck-cli compare` reads all three back
  (up to its 512 MiB limit; an export larger than that is refused). Excel opens a file by double-click with the
  separator of its language: `,` in English, `;` in German, French or Swiss settings; a file with the other one
  puts each row in one cell (import it with Data › From Text/CSV instead). LibreOffice asks for the separator when opening the file.

- **planck's maps of other quantities** are 32-bit float TIFFs marked in their ImageDescription tag, which is the
  marker below followed by nothing or a NUL, so planck never opens them as temperatures (a version that predates a marker does; opening one says what it is;
  a folder's list passes it over):
  - the uncertainty map, each pixel's standard uncertainty (k = 1) in kelvin: "planck uncertainty map: standard
    uncertainty (k = 1) in kelvin, not temperatures";
  - the surface humidity map (`docs/building.md`), each pixel's surface relative humidity in per cent, `NaN` where
    there is none: "planck surface humidity map: the inside air's relative humidity at each surface in per cent,
    not temperatures". Its CSV form is plain text as the temperatures' above, in per cent. planck 0.2 and earlier
    know only the uncertainty map's marker: they would read a surface humidity map as temperatures;
  - the fRsi map (`docs/building.md`), each pixel's temperature factor (a ratio), `NaN` where there is none: "planck
    fRsi map: each surface's temperature factor (0 at the outside air's temperature, 1 at the inside's), not
    temperatures". Its CSV form is plain text as the temperatures' above. planck 0.3 and earlier know only the other
    two markers: they would read an fRsi map as temperatures.

- **planck's panoramas** (`docs/stitching.md`) are temperatures, as above, with an ImageDescription that starts
  "planck panorama" and lists the frames they were stitched from and where each was placed. planck opens them as
  thermograms and makes that list a note; they have no field of view (their pixels are angles, not a lens's). A
  second page, one byte a pixel (ImageDescription `planck panorama frames`), names the frame each pixel came from:
  its number in that list, from 0, or 255 for none.

These are planck's own conventions, documented here so other tools can read the files.

## Emissivity image

What `mask.importEmissivity` reads (`docs/measurements.md`, "Emissivity image"): one emissivity per pixel of the
thermal image, rows from the top.

- **TIFF:** one sample per pixel. Floating-point samples (32- or 64-bit) are the emissivity; 8- and 16-bit unsigned
  integer samples are a fraction of their largest value (255 or 65 535 is 1). planck's other maps (uncertainty,
  surface humidity, fRsi) are refused.
- **PNG:** 8- or 16-bit grayscale without alpha, a fraction of the largest value as for TIFF.
- **CSV** (a `.csv` or `.txt` name): as `planck-cli compare` reads temperatures (separators, a header, a decimal
  comma), the values taken as they are. A line of empty fields only is skipped, as there: write `NaN` or 0 for a row
  without emissivities.

`NaN`, an empty field and 0 are pixels without an emissivity (the image's is taken); any other value must be from 0.01
to 1, as a local emissivity (in an 8-bit image, 3 is the lowest: 0.012). An image of another size than the thermal
image is refused before its pixels are decoded. These are planck's conventions.

## Measurement statistics

The measurements' statistics, one row per measurement, as the viewer shows them (Export › Measurements…, `planck-cli
export FILE --measurements -o stats.csv|stats.json`, command `export.measurements`). Temperatures are in °C, each
the shortest decimal that reads back as the same 32-bit float; uncertainties are standard (k = 1) in kelvin, as
short a decimal as that too (rounded to a 32-bit float), and
are written only when the parameters' uncertainties are given.

- **CSV:** a header row, then one row per measurement, lines ending in `\r\n` (as RFC 4180 has it):
  `name,kind,camera,pixels,min_celsius,max_celsius,mean_celsius,`
  `median_celsius,p5_celsius,p95_celsius,std_dev_k,variance_k2`, then `u_min_k,u_max_k,u_mean_k` with uncertainties,
  then `local_emissivity,local_reflected_celsius,local_distance_m` when any measurement has local parameters (empty
  where it follows the image's), then `alarms` when there are alarm thresholds: the names of those the measurement
  crosses, then those undecided marked `?`, joined with `; `, then `pixel_m,length_m,area_m2` when any measurement
  has a size: the pixel's width on the object, a line's length and a region's area (empty where it has none, or no
  such size) (`docs/measurements.md` says how each is computed). Separated as the temperature CSV (comma, semicolon with a
  decimal comma, or tab). `kind` is
  `spot`, `box`, `ellipse`, `polygon`, `line` or `polyline`; `camera` is `true` for a measurement as the camera stored it (one
  moved or renamed in planck is one's own); `pixels` is how many temperatures were read (an area's pixels with a
  temperature; a line's or polyline's samples along it, so a pixel may count more than once). A measurement that
  covers no pixel with a temperature has `0` and empty fields. A name holding the separator, a quote or a line break
  is quoted (its quotes doubled); one starting with `=`, `+`, `-` or `@` gets an apostrophe first, so a
  spreadsheet takes it as text, not a formula.
- **JSON:** one object: `"planck": "measurements"`, `"version": 1`, `savedBy`, `file` (`name`, `width`, `height`),
  `unit`, `parameters` (as a saved analysis holds them; `null` for a file of temperatures) and `measurements`, each
  with `name` (as it is), `kind`, `camera`, `shape` (as a saved analysis holds it), `pixels`, `min`, `max`, `mean`,
  `median`, `p5`, `p95` (°C), `stdDev` (kelvin), `variance` (K²) (`null` where there is none; `unit` names each unit),
  `histogram` (`lo` and `hi` in °C and `counts`, 32 equal bins between them, one where they are the same, as
  `docs/measurements.md` describes; `null` where there is none), `parameters` when it has local ones (as a saved
  analysis holds them; its numbers are read with them), `readWith` for a radiometric file (`parameters`: each one it
  was read with, as `params.set` names and takes it, with `name`, `value`, `source` (`file`, `changed` or `local`)
  and, where changed, `file` (the file's value); `partlyLocal`: the measurements whose local parameters part of it was
  read with, when there are any; `partlyMasked`: the emissivity mask's regions part of it was read with, when there
  are any; `partlyEmissivityImage`: `true` when part of it was read with the emissivity image) and, with
  uncertainties, `uncertainty` (`min`, `max`, `mean`). When there are temperature differences, `differences` too, each
  with `a` and `b` (the measurements' names), `ofA` and `ofB` (`max`, `min`, `mean` or `median`) and `difference`
  (kelvin, `null` where there is none; `unit` then has `difference` too). When there are formulas, `formulas` too,
  each with `name`, `formula` (its text with the measurements' names) and `value` (`null` where there is none),
  computed with temperatures in the viewer's unit, which `unit.formula` names (`celsius`, `fahrenheit` or `kelvin`).
  When there are alarm thresholds, `thresholds` too, each as a saved analysis holds it (`name`, `above` or `below` in
  °C, or in `on`'s unit, `of`, `on`, `only`) with `verdicts`, one per measurement: `crossed`, `clear`, `undecided`,
  `no reading`, `no climate`, or `null` where it does not check that measurement (`unit.threshold` is then
  `celsius`, the unit of a limit on the temperature). When any measurement has a size on
  the object, each has `size` (`null` where it has none): `area` (m²) or `length` (m), with `pixel` (the pixel's
  width, m; for a spot, its only size), `distance` (m) and `distanceFrom` (`parameter`, `measurement`, `hand` or
  `file`); and the top level has `size`, the image's scale: `fieldOfView` (degrees), `fieldOfViewFrom` (`file` or
  `hand`), `distance`, `distanceFrom` and `pixel`, or `reason` where there is none, and `byHand` (`fov`, `distance`)
  with what was given by hand (`unit.size` names the units). Indented, or without spaces when that would be 16 MiB or
  more (traced regions with thousands of corners).

A JSON export never writes over a saved analysis: not the open file's, nor any `….planck.json`, nor through a link
to one. An existing `.json` file is replaced only if it is such an export already; any other (a saved analysis
under another name, or another program's file) is refused. A CSV export, as every other export, refuses any
`.json` name.
