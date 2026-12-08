# Radiometry: from raw values to temperatures

This page states every equation planck uses to turn a camera's raw values into object temperatures, where each one
comes from, what it assumes, how it behaves at its limits, how it is verified, and how uncertain parameters make a
temperature uncertain (section 8). The code is `crates/thermogram/src/radiometry.rs`; the tests are
`crates/thermogram/tests/it/radiometry.rs`. Where a file format stores the constants is in [formats.md](formats.md).
References in brackets are listed at the end.

**What this page does not claim.** The equations below are verified as mathematics: planck computes what they
say, to within a thousandth of a kelvin. No camera model is validated physically against a calibrated black-body
source yet. Whether a camera maker's own software uses exactly these equations is known only where
[formats.md](formats.md) reports a comparison with it.

## Symbols

| Symbol | Meaning | Unit |
|---|---|---|
| `S` | signal the detector receives, in the camera's units (raw value or radiance, see 1) | – |
| `W(T)` | signal of a black body at temperature `T` | – |
| `T_obj`, `T_refl`, `T_atm`, `T_win` | object, reflected apparent, air and window temperature | K |
| `ε` | object emissivity, `0 < ε ≤ 1` | – |
| `τ` | transmission of the air between object and camera, `0 < τ ≤ 1` | – |
| `w` | transmission of an external infrared window, `0 < w ≤ 1` (1 = no window) | – |
| `d` | distance from object to camera | m |
| `RH` | relative humidity, `0..1` | – |

## 1. The black body's signal: the camera's calibration

A radiometric camera's raw value is linear in the radiation that reaches its detector. Its calibration says which
signal a black body at temperature `T` gives. planck knows two kinds.

**Fitted curve** (radiometric JPEG and FFF files). The camera stores five constants [F1]:

    W(T) = R1 / (R2 · (exp(B / T) − F)) − O          T(W) = B / ln(R1 / (R2 · (W + O)) + F)

This is the Planck-shaped calibration curve of infrared cameras, `V = R / (exp(B / T) − F) + O`, with `R`, `B`,
`F` and `O` fitted to black-body measurements [2, eq. 10 and 11; after 3]. The form with `R1`, `R2` and `−O`,
as the file stores it, is printed in [6, eq. 5 and 8]; [7] gives it as the camera's calibration (eq. 3.12, 3.16,
4.3 and 4.4) and derives its shape from Planck's law integrated over the camera's spectral sensitivity (eq. 4.5). `B` plays the part of `c₂/λ` at the
band's effective wavelength [2, eq. 12]. The file splits `R` into `R1 / R2` and stores `O` with the opposite sign
[F1]. Raw values are this signal directly.

**Calibration table** (InfraTec IRB files). The file lists raw values for up to five black-body temperatures and
a wavelength `λ` [F2]. The signal is spectral radiance at `λ` by Planck's law [1, eq. 3], without its constant
factor (which cancels):

    W(T) = 1 / (exp(c₂ / (λ · T)) − 1)          T(W) = c₂ / (λ · ln(1 / W + 1))

with `c₂ = h·c/k = 14 387.77 µm·K` [4]. Raw values are linear in `W` between neighbouring table points. That
interpolation is not from InfraTec's documentation; it is what reproduces the temperatures InfraTec's viewer
shows for the maintainer's files, where interpolating in temperature does not [F2]. Outside the table's first and
last points there is no temperature.

**Testo BMT files** store temperatures, not raw values, with the camera's emissivity and reflected temperature
already applied [F3]. planck shows them as stored and cannot recompute them; nothing below applies to them.

## 2. The measurement equation

The detector receives the object's own radiation and the surroundings' radiation reflected by it, both weakened by
the air, and the air's own radiation [1, eq. 11 to 15; 7, eq. 3.11]:

    S = ε·τ·W(T_obj) + (1 − ε)·τ·W(T_refl) + (1 − τ)·W(T_atm)

solved for the object [1, eq. 16; 7, eq. 3.13]:

    W(T_obj) = (S − (1 − ε)·τ·W(T_refl) − (1 − τ)·W(T_atm)) / (ε·τ)

and `T_obj = T(W(T_obj))` by the calibration's inverse. [1] writes the equation with total radiation `σ·T⁴`;
cameras apply it to the signal of their own band, and so does planck [1, after eq. 16].

Assumptions [1, eq. 7 to 10]: the object is opaque and grey (its emissivity is the same over the camera's band),
so it reflects `1 − ε`; the surroundings it reflects act as one black body at `T_refl`; the air is a grey layer at
`T_atm` that emits `1 − τ`.

The three weights add up to 1, so the equation gives the same object signal in any units linear in the signal,
scaled or offset. Applying it to raw values directly, the fitted curve's offset `O` included, is therefore exact.
It also means that for a given scene `R1`, `R2` and `O` cancel out of the object temperature; only `B` and `F`
shape it.

## 3. An external infrared window

FLIR files store a window temperature and transmission [F1]; how the camera itself uses them is not known.
planck uses the window model of [7, eq. 3.18 and 3.19, after the maker's training material]: object, air, window,
air, camera, each layer passing part of what comes from behind it and adding its own radiation. planck takes the
special case its parameters can describe: the window reflects nothing (`R_w = 0`), so it emits `1 − w`; one
reflected temperature and one air temperature on both sides; and the window halfway, each half of the air path
passing `√τ` ([7] has a transmission for each half):

    S = √τ · ( w · ( √τ · (ε·W(T_obj) + (1 − ε)·W(T_refl)) + (1 − √τ)·W(T_atm) ) + (1 − w)·W(T_win) ) + (1 − √τ)·W(T_atm)

The two halves together pass `τ`, so with `w = 1` this is exactly the equation in section 2. (Evaluating the
atmosphere model at `d/2` for each half would not be: `τ(d/2)² ≠ τ(d)`.) The weights again add up to 1.

## 4. Atmospheric transmission

FLIR files store five constants `X, α1, α2, β1, β2` for the air's transmission [F1]. planck uses them in a
two-band model, with `t` the air temperature in °C:

    h = RH · exp(1.5587 + 0.06939·t − 0.00027816·t² + 0.00000068455·t³)
    τ(d) = X · exp(−√d · (α1 + β1·√h)) + (1 − X) · exp(−√d · (α2 + β2·√h))

`h` is the water-vapour concentration in g/m³. Both equations are printed in [6, eq. 6 and 7], which attributes
them to Minkina and Dudzik's monograph [7] and adds that `X, α1, α2, β1, β2` come from curve fits to LOWTRAN
simulations and are stored in each image's header. [7] itself does not print them: it describes the maker's model
as a function of humidity, distance and air temperature with nine empirically adjusted coefficients, which the
maker made available to its authors for research only (section 3.2, eq. 3.15; also [5]). planck's form has nine
such numbers (five per camera, four in the water-vapour polynomial), which fits, but [6] is the only published
text of the equations, and whether a given camera computes exactly this is not confirmed; the size of its effect in the maintainer's files is
in [formats.md](formats.md). Files without these constants have all of them zero, which gives `τ = 1` at every
distance.

**Range.** With typical constants (`X = 1.9`, so the second band enters with a negative weight, and negative
`β`), `τ` falls with distance and stays within 0..1 up to 500 m from −20 to 40 °C at any humidity. Further away
in warm, humid air it eventually falls below zero (from about 870 m in saturated air at 40 °C, 1 700 m at 30 °C,
3 800 m at 20 °C). planck keeps `τ` within 0..1 and refuses parameters once almost nothing reaches the camera
(section 5); close to that limit, temperatures are still computed but mean little.

## 5. Numerical behaviour and bounds

planck computes in double precision and stores temperatures as 32-bit floats (a few µK at ordinary
temperatures). Every result is a temperature above absolute zero or no temperature; none is infinite.

| Case | Result |
|---|---|
| `ε` not in `0 < ε ≤ 1`, `w` not in `0 < w ≤ 1`, a temperature taking part at or below absolute zero, an unusable calibration | refused: no temperatures, and the reason is shown |
| `ε·τ·w` at or below `2.2·10⁻¹⁶` (the rounding of a double): almost nothing of the object reaches the camera | refused with that reason |
| A raw value on the far side of what the reflection, the air and the window alone give: the object's share is past the calibration's zero (for a table `W(T_obj) ≤ 0`; for a fitted curve `R1 / (R2 · (W(T_obj) + O)) ≤ 0`, i.e. `W + O ≤ 0` when `R1/R2 > 0`) | no temperature at that pixel, also where `F > 1` would give one from beyond the curve's pole |
| A raw value outside a calibration table's points | no temperature at that pixel |
| With `F < 1`, a signal at or beyond the curve's limit for infinite temperature, `R1 / (R2 · (1 − F)) − O`: at or above it for `R1/R2 > 0`, at or below it for `R1/R2 < 0` | no temperature at that pixel |
| Constants that would give a temperature beyond floating point or at absolute zero (e.g. an absurd `B`) | no temperature at that pixel |
| Very small `ε` or `w`, very hot or cold surroundings | a temperature, possibly far outside the camera's range: the equations hold, the result is only as good as the parameters |

Pixels without a temperature are counted and named: when a file opens ("N pixels have no temperature with the stored
parameters") and when parameters change ("Temperatures recomputed (N pixels have none with these parameters)").
Pixels outside an IRB file's calibration table have none under any parameters; they are named once, in the file's
notes (whenever the table is usable, also when other stored values are not), and left out of the count when
parameters change, which can then say only "Temperatures recomputed". Where there is a temperature, it changes
monotonically with the raw value: rising for tables and for fitted curves with `R1/R2 > 0` (all cameras seen so
far), falling for `R1/R2 < 0`.

## 6. Sensitivity

How far the computed object temperature moves when one parameter changes, the raw value staying the same: central
differences through planck's own conversion, for a long-wave fitted curve (`B = 1430.9 K`, `F = 1`, about 10 µm),
`T_refl = T_atm = 20 °C` and `τ = 0.95`. Each column changes one parameter by the step in its heading. Other
cameras' curves differ only in `B` and `F` (section 2), and mid-wave cameras (smaller `λ`, larger `B`) are less
sensitive to emissivity at the same temperatures.

<!-- sensitivity:begin -->
| Object | ε | ε +0.01 | T_refl +1 K | T_atm +1 K | τ +0.01 |
|---:|---:|---:|---:|---:|---:|
| 0 °C | 0.95 | +0.236 K | -0.066 K | -0.069 K | +0.236 K |
| 0 °C | 0.7 | +0.321 K | -0.534 K | -0.094 K | +0.236 K |
| 0 °C | 0.3 | +0.749 K | -2.910 K | -0.219 K | +0.236 K |
| 20 °C | 0.95 | 0.000 K | -0.053 K | -0.055 K | 0.000 K |
| 20 °C | 0.7 | 0.000 K | -0.429 K | -0.075 K | 0.000 K |
| 20 °C | 0.3 | 0.000 K | -2.334 K | -0.175 K | 0.000 K |
| 50 °C | 0.95 | -0.279 K | -0.040 K | -0.042 K | -0.279 K |
| 50 °C | 0.7 | -0.378 K | -0.328 K | -0.058 K | -0.279 K |
| 50 °C | 0.3 | -0.883 K | -1.787 K | -0.134 K | -0.279 K |
| 100 °C | 0.95 | -0.655 K | -0.029 K | -0.031 K | -0.655 K |
| 100 °C | 0.7 | -0.889 K | -0.237 K | -0.042 K | -0.655 K |
| 100 °C | 0.3 | -2.075 K | -1.290 K | -0.097 K | -0.655 K |
| 300 °C | 0.95 | -2.029 K | -0.016 K | -0.017 K | -2.029 K |
| 300 °C | 0.7 | -2.753 K | -0.129 K | -0.023 K | -2.029 K |
| 300 °C | 0.3 | -6.425 K | -0.703 K | -0.053 K | -2.029 K |
<!-- sensitivity:end -->

Reading the table:

- An object at the temperature of its surroundings reads the same at any emissivity and transmission: it gives
  the same signal whether it emits or reflects.
- Emissivity matters more the further the object is from its surroundings and the lower its emissivity. At 300 °C
  and `ε = 0.3`, an emissivity off by 0.01 moves the result by 6 K.
- Reflected temperature matters more the lower the emissivity: at `ε = 0.3` an error of 1 K in `T_refl` moves a
  room-temperature object by more than 2 K.
- Air temperature matters little over short paths: here `1 − τ = 0.05`.
- With `T_refl = T_atm`, the signal depends on `ε` and `τ` only through their product `ε·τ`. The `τ` column is
  therefore the `ε` column times `ε/τ`, and at `ε = τ = 0.95` the two are equal.

The table is computed by a test, which fails if it differs from what planck computes.

## 7. Verification

| What | How | Tolerance |
|---|---|---|
| Each correction (emissivity, reflected temperature, atmospheric transmission, window, calibration table) | planck against worked examples computed independently by `docs/radiometry-reference.py` (plain Python from the equations above, not from planck's code) | 10⁻⁶ K; raw values 10⁻⁴ |
| Round trip `T → raw → T` | 1 620 synthetic scenes generated per calibration (all checked for the fitted curve, the 1 361 within range for the table) (−40 to 500 °C, `ε` 0.1 to 1, surroundings colder and warmer, no air to 100 m of humid air, no window to one passing 30 %) through a second implementation of the measurement equation in the tests and back through planck, for a fitted curve and a table | 0.001 K |
| Files | every pixel of a generated radiometric JPEG and IRB file against the reference for its stored raw value; for the JPEG also against the scene it was made from (at 1 m, so the air plays little part) | 0.001 K; plus half a raw step |
| Bounds | the cases in section 5, with fitted curves of `F` below, at and above 1; every raw value 0 to 65535 under extreme parameters | as stated |
| Atmosphere model | `τ` against the reference, and its range (section 4) | 10⁻¹² |
| Units | a scene read with changed parameters gives the same object temperature through curves with other `R1`, `R2` and `O` (section 2) | 10⁻⁶, relative |
| Sensitivity | the table in section 6 | exact text |

These run in `cargo xtask ci`. The roadmap's provisional target for the analytic round trip, 0.001 K, is met.
Comparisons with camera makers' software and physical validation are separate steps of the roadmap (P0).

## 8. Uncertainty propagated from assumed input uncertainties

The parameters of the measurement equation are rarely known exactly: an emissivity from a table, a reflected
temperature estimated. When the user states a **standard uncertainty** (k = 1) for some of them, planck propagates
these to every temperature. Nothing is propagated when none is given (the default).

**Method.** First-order propagation for uncorrelated inputs, the GUM's law of propagation of uncertainty [8, eq.
10]: `u(T)² = Σᵢ (∂T/∂xᵢ · u(xᵢ))²`. Each contribution `∂T/∂xᵢ · u(xᵢ)` is found by finite differences over the
uncertainty itself, a central-difference variant of Kragten's technique [9] (his moves each input one way only):
the temperature is converted again with input `xᵢ` moved by `+u(xᵢ)` and by `−u(xᵢ)`, and the contribution is half
the difference. Where one direction leaves the input's range (an emissivity of 1 cannot rise, a humidity of 0
cannot fall, a distance not below 0), the one-sided difference is used; where both do, the uncertainty is refused.
Where one direction leaves a pixel without a temperature (a low emissivity and a warmer surrounding can leave a
cold pixel's signal below what the surroundings alone reflect), that pixel takes the one-sided difference too;
where both do, its uncertainty is unknown, and so is that of every measurement reading it.

A pixel's contributions depend on its raw value alone, since all pixels share the parameters. They are computed
once for each raw value the image holds, at most 65 536, whatever the image's size. Inputs the file does not use
(the atmosphere's without an atmosphere model, the window's temperature without a window) are left out; given only
such inputs, the uncertainties are refused rather than shown as ± 0. Results show two decimals, or two significant
digits where an uncertainty is smaller than that. The inputs are:

| Input | Unit of its uncertainty | Acts where |
|---|---|---|
| Emissivity `ε` | – | always |
| Reflected temperature `T_refl` | K | always |
| Air temperature `T_atm` | K | the file models the atmosphere |
| Distance `d` | m | the file models the atmosphere |
| Relative humidity `ω` | percentage points | the file models the atmosphere |
| Window transmission `w` | – | always |
| Window temperature `T_win` | K | behind a window (`w` < 1) |

**Measurements.** All pixels share the same parameters, so an input moves every pixel at once. The uncertainty of a
measurement's mean takes each input's contribution as the mean of its pixels' signed contributions. That is how far
the mean moves, and it is smaller than the mean of the sizes where pixels move opposite ways, for example on either
side of the reflected temperature. The minimum's and maximum's are those of the coldest and hottest pixel. That too
is first order: a moved input may make another pixel the coldest or hottest.

**What it is, and what it is not.**

- It is the spread the temperature has *if the inputs are as uncertain as assumed*: a statement about the
  assumptions, labelled as such wherever it is shown. It is not the camera's accuracy.
- It leaves out what is given no uncertainty. That includes the calibration constants, for which the makers
  publish none, the camera's noise, the detector's non-uniformity, and the reading of the raw value.
- Inputs are taken as uncorrelated. Minkina and Dudzik show by simulation that correlations between the inputs,
  for example between the reflected and the air temperature, change the combined uncertainty [7, chapter 5].
  Where they matter, this estimate is not sufficient.
- It is first order. Uncertainties large enough to bend the measurement equation (very low emissivity, very long
  distances) are where it is least exact; the one-sided differences at the ends of a range are only an
  approximation there.

**Verification** (`crates/thermogram/tests/it/uncertainty.rs`):

| What | How | Tolerance |
|---|---|---|
| Each contribution | against `\|∂T/∂x\|·u` with the derivative taken by central differences a thousand times finer, all seven inputs, at three pixels of a scene at 20 m in humid air behind a window | 1 % |
| Combined uncertainty | against a Monte Carlo simulation: 20 000 draws of all seven inputs from normal distributions with the stated uncertainties, as GUM Supplement 1 [10] describes, at three pixels | 3 % of the simulated standard deviation |
| Measurements | the mean's contributions against how far the mean of a box moves when each input moves; the minimum and maximum against their pixels; spots and lines | 10⁻⁴ K |
| Range ends | emissivity 1, humidity 1, a short distance and no window: the one-sided difference | 10⁻⁵ K |
| Inputs the file does not use | left out of the budget | exact |
| A pixel one way left without a temperature | every pixel of a scene at emissivity 0.3 under a ±15 K reflected temperature: the one-sided difference where one way has none, unknown where both have none | 10⁻⁵, relative |
| Refusals | negative, infinite or not-a-number uncertainties; an uncertainty past its range both ways; only inputs the file does not use; a file of temperatures | as stated |

## References

1. R. Usamentiaga, P. Venegas, J. Guerediaga, L. Vega, J. Molleda, F. G. Bulnes: *Infrared Thermography for
   Temperature Measurement and Non-Destructive Testing.* Sensors 14 (2014) 12305–12348.
   [doi:10.3390/s140712305](https://doi.org/10.3390/s140712305) (open access).
2. H. Budzier, G. Gerlach: *Calibration of Infrared Cameras with Microbolometers.* AMA Conferences 2015, IRS²
   2015, 889–894. [doi:10.5162/irs2015/1.1](https://doi.org/10.5162/irs2015/1.1) (open access).
3. N. Horny: *FPA camera standardisation.* Infrared Physics & Technology 44 (2003) 109–119. Cited by [2]; not
   read for planck.
4. CODATA 2018 recommended values: second radiation constant `c₂ = 1.438 776 877 · 10⁻² m·K` (exact since the 2019
   SI). <https://physics.nist.gov/cgi-bin/cuu/Value?c22ndrc>
5. W. Minkina, D. Klecha: *Atmospheric transmission coefficient modelling in the infrared for thermovision
   measurements.* J. Sens. Sens. Syst. 5 (2016) 17–23.
   [doi:10.5194/jsss-5-17-2016](https://doi.org/10.5194/jsss-5-17-2016) (open access). Section 3: the model FLIR
   cameras use depends on humidity, distance and air temperature; its explicit form is not published.
6. D. M. Aubrecht, B. R. Helliker, M. L. Goulden, D. A. Roberts, C. J. Still, A. D. Richardson: *Continuous,
   long-term, high-frequency thermal imaging of vegetation: Uncertainties and recommended best practices.*
   Agricultural and Forest Meteorology 228–229 (2016) 315–326.
   [doi:10.1016/j.agrformet.2016.07.017](https://doi.org/10.1016/j.agrformet.2016.07.017). Section 3.2, eq. 5 to
   8: the calibration curve, water vapour and transmission as planck uses them. Read in the authors' copy,
   <https://harvardforest1.fas.harvard.edu/publications/pdfs/Aubrecht_AgrForMeteor_2016.pdf>.
7. W. Minkina, S. Dudzik: *Infrared Thermography: Errors and Uncertainties.* Wiley, Chichester 2009.
   [doi:10.1002/9780470682234](https://doi.org/10.1002/9780470682234). Read: chapter 3 (measurement model, eq.
   3.11 to 3.19, including the window, and the statement that the atmosphere model is not published), chapter 4
   (calibration curve, eq. 4.3 to 4.5) and chapter 5.

8. JCGM 100:2008, *Evaluation of measurement data – Guide to the expression of uncertainty in measurement* (GUM).
   Section 5.1, eq. 10: the law of propagation of uncertainty for uncorrelated input quantities.
   [doi:10.59161/JCGM100-2008E](https://doi.org/10.59161/JCGM100-2008E) (free from the BIPM).
9. J. Kragten: *Calculating standard deviations and confidence intervals with a universally applicable spreadsheet
   technique.* The Analyst 119 (1994) 2161–2165. [doi:10.1039/AN9941902161](https://doi.org/10.1039/AN9941902161).
   The contribution of each input as the change of the result when the input moves by its uncertainty.
10. JCGM 101:2008, *Evaluation of measurement data – Supplement 1 to the GUM – Propagation of distributions using a
    Monte Carlo method.* [doi:10.59161/JCGM101-2008](https://doi.org/10.59161/JCGM101-2008) (free from the BIPM).

File-format sources, as in [formats.md](formats.md):

- **[F1]** the ExifTool FLIR tag documentation ([tags] in formats.md): which constants the file stores, and where.
- **[F2]** InfraTec IRB, section "Temperatures" in formats.md: the table, its wavelength, and the comparison with
  InfraTec's viewer.
- **[F3]** Testo BMT in formats.md.
