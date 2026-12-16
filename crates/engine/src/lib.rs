//! planck's engine (L1): the [`Session`] holds the open thermogram and everything the viewer and the command line
//! change about how it is shown and measured; [`cmd`] lists the commands that change it, by id.
//!
//! No GUI here: the desktop viewer and `planck-cli` run the same commands, so what one can do the other can too. Background work (the folder search, the parallax fit) runs on plain threads; the
//! caller drives it with [`Session::poll`].

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable, clippy::indexing_slicing)]

pub mod analysis;
pub mod climate;
pub mod clip;
pub mod cmd;
mod comparison;
pub mod differences;
pub mod emissivity;
pub mod folder;
pub mod formulas;
pub mod masks;
pub mod pair;
pub mod prefs;
pub mod project;
pub mod provenance;
pub mod report;
pub mod sensors;
pub mod size;
pub mod stats;
pub mod stitching;
pub mod thresholds;
pub mod thumbs;

pub use prefs::Prefs;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

use planck_thermogram::align::{self, Fit, Geometry, Plane};
use planck_thermogram::compare;
use planck_thermogram::compose::{self, Composite, Mode};
use planck_thermogram::histogram::{self, Histogram};
use planck_thermogram::measure::{self, Measurement, Shape};
use planck_thermogram::palette::Isotherm;
use planck_thermogram::uncertainty::{self, Propagation, ReadingBudget, Uncertainties};
use planck_thermogram::{Palette, Radiometry, RegionParameters, Stats, Thermogram, Unit, palette, plain, region};

pub use cmd::{CommandSpec, commands};

/// How the open thermogram is shown. Changed through commands; kept when another file opens (except the
/// alignment shift, which belongs to one file). Serialised whole for agents (the MCP server's `inspect`), so a
/// setting added here shows there too.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct View {
    pub palette: Palette,
    pub unit: Unit,
    /// The temperature range follows the image's minimum and maximum.
    pub auto_range: bool,
    /// The temperature range runs from the outside air (fRsi 0) to the inside air (fRsi 1), and follows the climate:
    /// pictures taken on different days, with their own climates, compare by colour. Not with `auto_range`.
    pub climate_range: bool,
    /// Displayed temperature span, °C.
    pub range: (f32, f32),
    pub mode: Mode,
    /// Strength of the photo's edges on the thermal image, 0..1.
    pub edges: f32,
    /// Use the automatic parallax correction when it is clearly better.
    pub auto_align: bool,
    /// Manual alignment shift, photo pixels.
    pub shift: (f32, f32),
    pub mark_extremes: bool,
    /// Smooth the picture between pixels (off: show the pixels).
    pub interpolate: bool,
    /// Colours of the palette: 0 smooth, else 2 to [`palette::MAX_COLOURS`] flat bands (one more than the breaks).
    pub colours: u8,
    /// Temperatures below / above these (°C) are transparent: the photo shows through in Overlay, the background in
    /// Thermal view. `None`: off.
    pub below: Option<f32>,
    pub above: Option<f32>,
    /// Temperatures in this band show in its colour, in both views and in renders. `None`: off.
    pub isotherm: Option<Isotherm>,
    /// The Thermal view shows each pixel's propagated uncertainty instead of its temperature (only while
    /// uncertainties are given).
    pub uncertainty_map: bool,
}

impl Default for View {
    fn default() -> Self {
        Self {
            palette: Palette::default(),
            unit: Unit::default(),
            auto_range: true,
            climate_range: false,
            range: (0.0, 40.0),
            mode: Mode::Thermal,
            edges: 0.0,
            auto_align: true,
            shift: (0.0, 0.0),
            mark_extremes: false,
            interpolate: false,
            colours: 0,
            below: None,
            above: None,
            isotherm: None,
            uncertainty_map: false,
        }
    }
}

/// How a colour scale steps (see [`Session::set_scale`]).
#[derive(Debug, Clone, PartialEq)]
pub enum Steps {
    /// 0: smooth; else this many colours with even breaks.
    Even(usize),
    /// Breaks placed by hand, °C.
    Placed(Vec<f32>),
}

/// State of the automatic parallax correction for the open file.
enum FitJob {
    NotNeeded,
    Running { cancel: Arc<AtomicBool>, rx: mpsc::Receiver<Result<Fit, String>> },
    Done(Fit),
    Failed(String),
}

/// What the parallax correction is doing, for display.
#[derive(Debug, Clone, PartialEq)]
pub enum FitStatus {
    /// Not run: nothing shown uses the photo alignment.
    NotNeeded,
    Running,
    Done(Fit),
    Failed(String),
}

/// An open thermogram and what is derived from it.
pub struct Doc {
    pub path: PathBuf,
    pub t: Thermogram,
    /// Parameters as read from the file, for "Reset".
    pub file_radiometry: Option<Radiometry>,
    pub stats: Option<Stats>,
    /// Pixels of the coldest and hottest temperature.
    pub extremes: Option<((usize, usize), (usize, usize))>,
    /// Working copy of the measurements (starts as the file's; never written back to it).
    pub measurements: Vec<Measurement>,
    /// Temperature differences between the measurements (none to start with).
    pub differences: Vec<planck_thermogram::difference::Difference>,
    /// Custom formulas over the measurements (none to start with).
    pub formulas: Vec<planck_thermogram::formula::Formula>,
    /// Alarm thresholds checked against the measurements (none to start with).
    pub thresholds: Vec<planck_thermogram::threshold::Threshold>,
    /// The field of view and the distance given by hand for the measurements' size (none to start with).
    pub size: size::SizeSet,
    /// The inside air given by hand or taken from a sensor log: its dew point and surface humidity
    /// (`docs/building.md`).
    pub climate: Option<planck_thermogram::humidity::Climate>,
    /// Where the climate came from, when not given by hand: "the sensor log NAME" (saved with it).
    pub climate_from: Option<String>,
    /// The outside air's temperature given by hand, °C, for fRsi (only with a climate).
    pub outside_c: Option<f64>,
    /// When a surface is at risk of mould or condensation (only meaningful with a climate).
    pub limits: planck_thermogram::building::Limits,
    /// The surfaces at risk shown on the picture.
    pub show_risk: bool,
    /// The emissivity mask ([`masks`]): regions read with their own parameters, under the measurements' local ones,
    /// giving no readings of their own (none to start with). Each is held as a measurement with parameters.
    pub mask: Vec<Measurement>,
    /// Notes about the image, for its report (none to start with).
    pub notes: String,
    /// The report page's layout ([`report`]); `None`: the built-in one.
    pub report: Option<report::Layout>,
    /// The file the analysis in use was last applied from or saved to, when that is not the sidecar beside the
    /// thermogram (nor the open project's; a project closed is named): what the report's provenance names. `None`
    /// otherwise.
    pub analysis_from: Option<String>,
    /// The emissivity image ([`emissivity`]): one emissivity per pixel, under the mask and the measurements' local
    /// parameters (none to start with).
    pub emissivity: Option<Arc<emissivity::Emissivities>>,
    /// The comparison kept with the analysis ([`pair`]): saved with it and opened again with it.
    pub pair: Option<pair::Pair>,
    pub stored_geometry: Option<Geometry>,
    /// The temperatures' uncertainties from the session's [`Uncertainties`], if any are given.
    pub propagation: Option<Propagation>,
    /// Why the given uncertainties can't be propagated for this file.
    pub uncertainty_problem: Option<String>,
    /// [`Thermogram::fingerprint`] of the image as read.
    pub fingerprint: u64,
    /// The analysis as last opened, applied or saved (see [`Session::unsaved`]).
    baseline: Option<analysis::Seen>,
    /// The analysis as the file gave it, before its sidecar was applied (for [`Session::revert_analysis`]).
    file_state: Option<analysis::Snapshot>,
    /// What became of its sidecar.
    sidecar: analysis::SidecarState,
    /// A saved analysis was applied to it (its sidecar or one chosen), and not gone back from: the settings before
    /// the first one, and as the last one left them. What the analysis set and nobody changed since is its file's,
    /// not the session's, and doesn't go on to the next file.
    applied: Option<(analysis::Snapshot, analysis::Snapshot)>,
    /// The range mode was chosen by hand since the last analysis was applied: it is the session's, and goes on to the
    /// next file as it is then, even when it is the mode the analysis set.
    range_by_hand: bool,
    fit: FitJob,
    edge_plane: Option<Plane>,
    composite: Option<Composite>,
    /// The picture no longer matches the settings.
    stale: bool,
}

impl Doc {
    fn new(path: PathBuf, t: Thermogram) -> Self {
        let file_radiometry = t.metadata.radiometry;
        let stored_geometry = Geometry::stored(&t);
        let measurements = t.measurements.clone();
        let fingerprint = t.fingerprint();
        let mut doc = Doc {
            path,
            t,
            file_radiometry,
            stats: None,
            extremes: None,
            measurements,
            differences: Vec::new(),
            formulas: Vec::new(),
            thresholds: Vec::new(),
            size: size::SizeSet::default(),
            climate: None,
            climate_from: None,
            outside_c: None,
            limits: planck_thermogram::building::Limits::default(),
            show_risk: false,
            mask: Vec::new(),
            notes: String::new(),
            report: None,
            analysis_from: None,
            emissivity: None,
            pair: None,
            stored_geometry,
            propagation: None,
            uncertainty_problem: None,
            fingerprint,
            baseline: None,
            file_state: None,
            sidecar: analysis::SidecarState::None,
            applied: None,
            range_by_hand: false,
            fit: FitJob::NotNeeded,
            edge_plane: None,
            composite: None,
            stale: true,
        };
        doc.refresh_stats();
        doc
    }

    fn refresh_stats(&mut self) {
        self.stats = self.t.stats();
        self.extremes = extremes_of(&self.t);
    }

    fn cancel_fit(&mut self) {
        if let FitJob::Running { cancel, .. } = &self.fit {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    /// The last composed picture (it may be older than the settings until [`Session::update_picture`] runs).
    pub fn composite(&self) -> Option<&Composite> {
        self.composite.as_ref()
    }

    /// The thermal area the picture shows, `x0, y0, x1, y1` in thermal pixels (end excluded).
    pub fn shown_area(&self) -> Option<[f32; 4]> {
        self.composite.as_ref().and_then(|c| c.thermal).map(|m| m.area)
    }
}

/// A running folder search.
struct Search {
    delta: isize,
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<folder::Found>,
    /// The file being read, for a file chosen from the folder (`delta` 0).
    opening: Option<PathBuf>,
    /// The analysis shown when the read began: changed by the time it ends, the file read is not shown.
    analysis: Option<analysis::Seen>,
}

/// What a measurement's reading depends on: the file opened, its parameters, the measurements, the uncertainties
/// propagated for the image, and those given (propagated for a measurement's own parameters).
/// What the readings depend on: the file, its parameters, the measurements and the mask (which the picture they
/// read is made with), and the uncertainties.
pub(crate) type ReadingsKey =
    (u64, Option<String>, (Vec<Measurement>, Vec<Measurement>, Option<u64>), Option<Vec<(uncertainty::Input, f64)>>, Vec<(uncertainty::Input, f64)>);

/// Where each measurement's parameters come from, for [`Session::provenances`].
pub type Provenances = Arc<[Option<provenance::Provenance>]>;

/// Each measurement's reading and the uncertainties of it, for [`Session::readings`].
pub type Readings = Arc<[(Option<measure::Reading>, Option<ReadingBudget>)]>;

/// What a histogram depends on: the file opened, its parameters, the measurement (none: the whole image) and the
/// bins.
type HistogramKey = (u64, Option<String>, Option<Measurement>, usize, Option<PictureKey>);

/// The parameters as a cache key ([`Radiometry::key`]): equal to themselves even with a `NaN` in a field the file
/// doesn't use, which a comparison of the numbers never finds equal (so nothing would ever be reused).
fn radiometry_key(r: Option<Radiometry>) -> Option<String> {
    r.as_ref().map(Radiometry::key)
}

/// The image recomputed with a measurement's own parameters ([`Thermogram::with_parameters`]), and the session's
/// uncertainties propagated for it.
pub struct Own {
    pub t: Thermogram,
    pub propagation: Option<Arc<Propagation>>,
}

/// The picture: the image, with each pixel inside a measurement with local parameters read with those (the last
/// such measurement in the list where several cover it). What is shown, the colour scale's range, the temperature
/// under the pointer, the image's statistics and the measurements without local parameters read it.
pub struct Picture {
    pub t: Thermogram,
    /// Per pixel, row by row: 0 for the image's parameters, `k` for the `k`-th entry in `owners` whose parameters
    /// it is read with. One buffer serves both the uncertainties and where the parameters come from.
    owner: Vec<u16>,
    /// Per mask region or measurement taking pixels, in turn: which it is and its set of parameters in `layers`.
    owners: Vec<(Layer, usize)>,
    /// Per distinct set of local parameters, the uncertainties propagated with it (where they are given): all a
    /// pixel read with them needs besides its temperature, which the picture holds, and its raw value, the image's.
    layers: Vec<Option<Arc<Propagation>>>,
    pub stats: Option<Stats>,
    /// Pixels of the coldest and hottest temperature.
    pub extremes: Option<((usize, usize), (usize, usize))>,
    /// Each pixel's propagated uncertainty and the largest of them, worked out when first asked for.
    uncertainty: std::sync::OnceLock<Option<(Arc<[f32]>, f32)>>,
}

impl Picture {
    /// The propagation for the local parameters pixel (`x`, `y`) is read with: `None` for the image's parameters,
    /// `Some(None)` for local ones without uncertainties propagated.
    fn local_at(&self, x: usize, y: usize) -> Option<Option<&Propagation>> {
        let &(_, set) = self.owner_at(x, y)?;
        self.layers.get(set).map(|p| p.as_deref())
    }

    /// The measurement (its position and set of parameters) whose local parameters pixel (`x`, `y`) is read with.
    pub(crate) fn owner_at(&self, x: usize, y: usize) -> Option<&(Layer, usize)> {
        // Past the right edge, the index would land in the next row.
        if x >= self.t.width() || y >= self.t.height() {
            return None;
        }
        let k = *self.owner.get(y * self.t.width() + x)?;
        self.owners.get(usize::from(k).checked_sub(1)?)
    }
}

/// What a measurement reads: the image, the image with its own parameters, or the picture (the image with other
/// measurements' local parameters in places).
pub enum ReadBy<'a> {
    Image(&'a Thermogram),
    Own(Arc<Own>),
    Picture(Arc<Picture>),
}

impl std::ops::Deref for ReadBy<'_> {
    type Target = Thermogram;
    fn deref(&self) -> &Thermogram {
        match self {
            ReadBy::Image(t) => t,
            ReadBy::Own(o) => &o.t,
            ReadBy::Picture(p) => &p.t,
        }
    }
}

/// What an [`Own`] depends on: the file opened, its parameters, the measurement's own, and the uncertainties given.
type OwnKey = (u64, Option<String>, String, Vec<(uncertainty::Input, f64)>);

/// What the image read with the emissivity image depends on: the file opened, its parameters and the image's id.
type ByEmissivityKey = (u64, Option<String>, u64);

/// What the [`Picture`] depends on: the file opened, its parameters, the measurements whose local parameters act
/// (with their places in the list, in order), the uncertainties given, and the emissivity image (its values'
/// fingerprint).
type PictureKey = (u64, Option<String>, Vec<(Layer, Measurement)>, Vec<(uncertainty::Input, f64)>, Option<u64>);

/// What reads a pixel of the picture with its own parameters: the emissivity image, a region of the emissivity mask
/// or a measurement with local parameters, by its place in its list. In this order, each over the one before: a
/// mask region wins over the emissivity image, a measurement's local parameters over both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Layer {
    EmissivityImage,
    Mask(usize),
    Measurement(usize),
}

/// Local parameters `p` change what a file with parameters `r` reads: an emissivity or reflected temperature, or a
/// distance where the file has an atmosphere model (without one, a distance changes nothing).
pub(crate) fn acts(p: &RegionParameters, r: &Radiometry) -> bool {
    p.emissivity.is_some() || p.reflected_c.is_some() || (p.distance_m.is_some() && r.models_atmosphere())
}

/// The coldest and hottest pixel of `t`.
fn extremes_of(t: &Thermogram) -> Option<((usize, usize), (usize, usize))> {
    let w = t.width().max(1);
    let mut cold: Option<(usize, f32)> = None;
    let mut hot: Option<(usize, f32)> = None;
    for (i, &c) in t.celsius().iter().enumerate().filter(|(_, c)| c.is_finite()) {
        if cold.is_none_or(|(_, v)| c < v) {
            cold = Some((i, c));
        }
        if hot.is_none_or(|(_, v)| c > v) {
            hot = Some((i, c));
        }
    }
    let at = |i: usize| (i % w, i / w);
    Some((at(cold?.0), at(hot?.0)))
}

/// Most images with own parameters kept (one per distinct set of them).
const OWN_KEPT: usize = 16;

#[derive(Default)]
struct ReadingsCache {
    key: Option<ReadingsKey>,
    readings: Option<Readings>,
}

/// The open thermogram, its folder, and how it is shown and measured.
pub struct Session {
    doc: Option<Doc>,
    /// Siblings of the open file that planck can open, sorted by name.
    folder: Vec<PathBuf>,
    /// Where `folder` lies: on disk, or in memory.
    files: folder::Files,
    /// Where a search that hit its limit stopped, and its direction; the next search that way continues there.
    resume: Option<(PathBuf, isize)>,
    search: Option<Search>,
    view: View,
    /// Breaks placed by hand, °C, ascending (`view.colours` is one more); `None`: even over the range.
    breaks: Option<Vec<f32>>,
    /// What a saved JPEG shows where the picture is transparent (a JPEG has no transparency): the front end's
    /// background; black unless set.
    background: [u8; 3],
    /// Counts the files opened, so a front end can drop state that belonged to the previous one.
    generation: u64,
    /// Standard uncertainties of the measurement parameters, assumed by the user (none at first); kept while
    /// browsing, for every file.
    uncertainties: Uncertainties,
    /// Counts the times the measurements were replaced whole (an analysis applied or gone back from), so a front end
    /// can drop what it held for one of them (a name being edited, the selection).
    replaced: u64,
    /// The page a file without a layout of its own gets (the viewer's choice, kept in its settings); `None`: the
    /// built-in one.
    default_report: Option<report::Layout>,
    /// The last thing that happened, for a status bar; `error: …` for failures.
    pub status: String,
    /// Thumbnails of the folder's files, made in the background.
    thumbs: thumbs::Thumbs,
    /// Apply a sidecar (`<file>.planck.json`) when a file opens.
    read_sidecars: bool,
    /// The analysis project open (its files listed as the folder; their analyses its own, not their sidecars).
    project: Option<project::Project>,
    /// The sensor log a file without a climate takes its climate from (`sensors.rs`).
    sensor_log: Option<sensors::SensorLog>,
    /// A project left by opening a file it doesn't list: what became of its sensor log, said as that file opens.
    left_project_note: String,
    /// The open file's analysis in the project couldn't be applied (why): a plain save keeps it. Apart from the
    /// sidecar's state, so applying or saving a sidecar doesn't clear it.
    project_refused: Option<(PathBuf, String)>,
    /// Which files on disk may be read ([`Session::set_read_guard`]).
    read_guard: folder::ReadGuard,
    /// Files being read by [`Session::open_at`]'s workers (one at most is started; a worker can't be stopped
    /// mid-read, so one replaced by another choice still counts until it ends).
    opening: Arc<std::sync::atomic::AtomicUsize>,
    /// A file chosen from the folder while another was still being read: opened when that read ends.
    /// A file chosen while another is read, with the analysis shown when it was chosen.
    next_open: Option<(PathBuf, Option<analysis::Seen>)>,
    /// A panorama being stitched ([`Session::stitch`]).
    stitch: Option<stitching::Job>,
    /// What the last panorama stitched found.
    stitch_report: Option<planck_thermogram::stitch::Report>,
    /// What the stitching that ended last said, until taken ([`Session::take_stitch_news`]).
    stitch_news: Option<String>,
    /// The file compared with the one shown ([`comparison`]), in a session of its own.
    compared: Option<Box<Session>>,
    /// Counts the files compared, opened or closed.
    compared_generation: u64,
    /// The Compare tab's two pictures, and what they were composed from.
    compared_pictures: Option<(comparison::PicturesKey, Composite, Composite)>,
    /// How the file compared lies over the file shown, for the pair it was found or given for.
    registered: Option<((u64, u64), comparison::Registered)>,
    /// The file compared less the file shown, and what it was worked out from.
    difference: std::cell::RefCell<Option<(comparison::DifferenceKey, Arc<planck_thermogram::register::Difference>)>>,
    /// The Compare tab shows the difference in place of the file compared: the comparison it was asked for.
    show_difference: Option<u64>,
    /// The file shown's measurements read on the file compared ([`Session::compared_readings`]).
    compared_readings: std::cell::RefCell<Option<(pair::ComparedReadingsKey, pair::ComparedReadings)>>,
    /// The session of a file compared (read only): a pair its analysis keeps is not opened (it would compare on and
    /// on, two files keeping each other back and forth).
    is_compared: bool,
    /// The file shown and the comparison (their generations) for which the comparison is the pair the analysis keeps.
    kept_for: Option<(u64, u64)>,
    /// What became of the pair the analysis last applied keeps, when not compared as kept or opening it said more.
    kept_note: Option<String>,
    /// The difference's colour span as last composed (kelvin either way).
    difference_span: Option<f32>,
    /// Which opening the last panorama stitched opened as ([`Session::stitch_opened`]).
    stitch_opened: Option<u64>,
    /// How many stitchings have begun ([`Session::stitches_begun`]).
    stitches_begun: u64,
    /// Held by the last stitching worker while it runs (stopped or not): one worker at a time.
    stitch_worker: Option<Arc<()>>,
    /// Reads started by [`Session::open_at`] (for tests).
    #[cfg(test)]
    reads: usize,
    /// The measurements' readings and their uncertainties, kept until what they depend on changes (the viewer asks
    /// for them every frame; a large polygon costs a scan of its edges).
    readings: std::cell::RefCell<ReadingsCache>,
    /// Each measurement's share at risk ([`Session::risk_shares`]), with what it was worked out for.
    risk: std::cell::RefCell<Option<climate::RiskCache>>,
    /// Where each measurement's parameters come from ([`Session::provenances`]), with what it depends on.
    pub(crate) provenance: std::cell::RefCell<Option<(ReadingsKey, Provenances)>>,
    /// The images recomputed with measurements' own parameters, kept so moving a measurement or drawing a profile
    /// doesn't recompute the image again (newest last).
    own: std::cell::RefCell<Vec<(OwnKey, Arc<Own>)>>,
    /// The picture last worked out, with what it depends on; `None` inside while no measurement has local
    /// parameters (the picture is the image).
    picture: std::cell::RefCell<Option<(PictureKey, Option<Arc<Picture>>)>>,
    /// The image read with the emissivity image, for the file, its parameters and the image's values (its id): made
    /// again only when one of those changes, not as measurements move.
    by_emissivity: std::cell::RefCell<Option<(ByEmissivityKey, Arc<Thermogram>)>>,
    /// What the picture shown was composed from ([`Session::update_picture`]).
    drawn: Option<PictureKey>,
    /// The histogram last asked for ([`Session::histogram`]), with what it depends on.
    histogram: std::cell::RefCell<Option<(HistogramKey, Option<Arc<Histogram>>)>>,
    /// The bytes a polygon or polyline takes saved, by its points (a hash of them and their count): counting a large
    /// one again for each addition or drag frame would cost a moment each ([`Session::check_room`]).
    saved_lens: std::cell::RefCell<std::collections::HashMap<(u64, usize), u64>>,
    /// The keys of that hash, random for each session (no shape can be made to look like another one).
    saved_lens_keys: std::collections::hash_map::RandomState,
}

impl Default for Session {
    fn default() -> Self {
        Self::new(View::default())
    }
}

impl Session {
    pub fn new(view: View) -> Self {
        Self {
            doc: None,
            folder: Vec::new(),
            files: folder::Files::Disk(None),
            resume: None,
            search: None,
            thumbs: thumbs::Thumbs::new(view.palette),
            opening: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            read_sidecars: true,
            project: None,
            sensor_log: None,
            left_project_note: String::new(),
            project_refused: None,
            read_guard: None,
            next_open: None,
            stitch: None,
            stitch_report: None,
            stitch_news: None,
            compared: None,
            compared_generation: 0,
            compared_pictures: None,
            registered: None,
            difference: std::cell::RefCell::default(),
            show_difference: None,
            compared_readings: std::cell::RefCell::default(),
            is_compared: false,
            kept_for: None,
            kept_note: None,
            difference_span: None,
            stitch_opened: None,
            stitches_begun: 0,
            stitch_worker: None,
            #[cfg(test)]
            reads: 0,
            view: View { edges: view.edges.clamp(0.0, 1.0), colours: clamp_colours(view.colours), ..view },
            breaks: None,
            background: [0, 0, 0],
            generation: 0,
            uncertainties: Uncertainties::default(),
            replaced: 0,
            default_report: None,
            status: String::new(),
            readings: std::cell::RefCell::default(),
            risk: std::cell::RefCell::default(),
            provenance: std::cell::RefCell::default(),
            own: std::cell::RefCell::default(),
            picture: std::cell::RefCell::default(),
            by_emissivity: std::cell::RefCell::default(),
            drawn: None,
            histogram: std::cell::RefCell::default(),
            saved_lens: std::cell::RefCell::default(),
            saved_lens_keys: std::collections::hash_map::RandomState::new(),
        }
    }

    /// Limits which files on disk this session reads (see [`folder::ReadGuard`]); applies to files opened from now
    /// on, their folders and the analyses beside them. A folder already open keeps its list and the guard it was read
    /// with (a later file.openAt or browse in it too) until a file is opened anew ([`Session::open`],
    /// [`Session::open_files`]): set it before the first open. Analysis projects are refused under a guard, and
    /// one open is closed ([`Session::close_project`]: its file then saves to its sidecar only as one opened without
    /// it, and its folder is listed again, as the guard lets it).
    pub fn set_read_guard(&mut self, guard: folder::ReadGuard) {
        let guarded = guard.is_some();
        self.read_guard = guard;
        // A project open lists and reads its files past the guard.
        if guarded && self.project.is_some() {
            let _ = self.close_project();
        }
    }

    /// Whether a file's sidecar is applied when it opens (default: yes). Off, a file opens without its sidecar; a
    /// file of the open project still gets the project's analysis (closing the project leaves that out too).
    pub fn set_read_sidecars(&mut self, on: bool) {
        self.read_sidecars = on;
    }

    pub fn doc(&self) -> Option<&Doc> {
        self.doc.as_ref()
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    /// Changes with every file opened.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Changes with every file opened, and whenever an analysis replaces the measurements.
    pub fn measurements_generation(&self) -> u64 {
        self.generation.wrapping_add(self.replaced)
    }

    /// The open file's place among the folder's files with thermogram extensions (from 0), and their number.
    pub fn position(&self) -> Option<(usize, usize)> {
        let doc = self.doc.as_ref()?;
        self.folder.iter().position(|p| p == &doc.path).map(|i| (i, self.folder.len()))
    }

    /// The files of the open file's folder planck may open (by extension), sorted by name; the open file among them.
    /// In a browser, the files given together.
    pub fn folder(&self) -> &[PathBuf] {
        &self.folder
    }

    /// The thumbnail of `path` (one of [`Session::folder`]), if made: otherwise it is made in the background, and
    /// asked for again on a later frame. Only files asked for since the last [`Session::poll`] are made; a path not
    /// in the folder gets none (`Failed`), and nothing is read for it.
    pub fn thumbnail(&mut self, path: &Path) -> Option<thumbs::Thumb> {
        self.thumbs.get(path)
    }

    /// Changes whenever the thumbnails start afresh (another palette, other files), so pictures made from older
    /// ones can be dropped.
    pub fn thumbnails_epoch(&self) -> u64 {
        self.thumbs.epoch()
    }

    /// Opens the folder's file at `index` (of [`Session::folder`]) in the background, keeping the folder as it is
    /// listed; the file shows after a later [`Session::poll`] (as a folder search's does, which this replaces). A
    /// file that doesn't open says so in the status and leaves the open one shown.
    ///
    /// One file is read at a time: a choice made while another is read waits for that read to end (the newest
    /// choice wins, and what the older read gave is dropped); choosing the file being read again changes nothing.
    pub fn open_at(&mut self, index: usize) -> Result<String, String> {
        let path = self.folder.get(index).cloned().ok_or_else(|| format!("index: the folder holds {} files", self.folder.len()))?;
        // The file being read: it stays the choice.
        if self.search.as_ref().and_then(|s| s.opening.as_ref()) == Some(&path) {
            self.next_open = None;
            // Chosen again (after the window asked about the changes): what is shown now is what counts.
            let state = self.analysis_state();
            if let Some(s) = self.search.as_mut() {
                s.analysis = state;
            }
            return Ok(String::new());
        }
        // The file shown: it stays, and a read for another choice is dropped.
        if self.doc.as_ref().is_some_and(|d| d.path == path) {
            if self.search.as_ref().is_some_and(|s| s.delta == 0) {
                self.search = None;
            }
            self.next_open = None;
            return Ok(String::new());
        }
        if self.opening.load(Ordering::Relaxed) > 0 {
            // Opened when the read now running ends (the status bar says a file is opening meanwhile). A file read
            // for an earlier choice stays known until then (its result is dropped), so choosing it again starts no
            // second read; a folder search ends.
            if self.search.as_ref().is_some_and(|s| s.opening.is_none())
                && let Some(search) = self.search.take()
            {
                search.cancel.store(true, Ordering::Relaxed);
            }
            self.next_open = Some((path, self.analysis_state()));
            return Ok(String::new());
        }
        let analysis = self.analysis_state();
        self.start_open(path, analysis)
    }

    /// Reads `path` in the background; `analysis` is what was shown when it was chosen (changed by the time the
    /// read ends, the file isn't shown).
    fn start_open(&mut self, path: PathBuf, analysis: Option<analysis::Seen>) -> Result<String, String> {
        if let Some(search) = self.search.take() {
            search.cancel.store(true, Ordering::Relaxed);
        }
        self.next_open = None;
        #[cfg(test)]
        {
            self.reads += 1;
        }
        let (files, folder, opening) = (self.files.clone(), self.folder.clone(), Arc::clone(&self.opening));
        let (tx, rx) = mpsc::channel();
        let target = path.clone();
        opening.fetch_add(1, Ordering::Relaxed);
        let started = background("open", move || {
            let found = catch_unwind(AssertUnwindSafe(|| match files.open(&path) {
                Ok(t) => folder::Found::Opened { path, t: Box::new(t), folder, skipped: 0 },
                Err(e) => folder::Found::Failed(format!("{}: {e}", file_name(&path))),
            }))
            .unwrap_or_else(|_| folder::Found::Failed("opening the file stopped unexpectedly".to_owned()));
            // Counted off before the result goes, so the poll that collects it may start a waiting choice.
            opening.fetch_sub(1, Ordering::Relaxed);
            let _ = tx.send(found);
        });
        if let Err(e) = started {
            self.opening.fetch_sub(1, Ordering::Relaxed);
            return Err(format!("cannot open the file: {e}"));
        }
        self.search = Some(Search { delta: 0, cancel: Arc::new(AtomicBool::new(false)), rx, opening: Some(target), analysis });
        Ok(String::new())
    }

    /// The last folder search stopped at its limit in direction `delta`: another search that way continues it.
    pub fn search_paused(&self, delta: isize) -> bool {
        self.resume.as_ref().is_some_and(|(_, d)| *d == delta)
    }

    /// The direction of a running folder search (-1 or 1), or 0 while a file chosen from the folder opens.
    pub fn searching(&self) -> Option<isize> {
        self.search.as_ref().map(|s| s.delta).or(self.next_open.as_ref().map(|_| 0))
    }

    pub fn fit_status(&self) -> FitStatus {
        match self.doc.as_ref().map(|d| &d.fit) {
            None | Some(FitJob::NotNeeded) => FitStatus::NotNeeded,
            Some(FitJob::Running { .. }) => FitStatus::Running,
            Some(FitJob::Done(f)) => FitStatus::Done(*f),
            Some(FitJob::Failed(e)) => FitStatus::Failed(e.clone()),
        }
    }

    /// Runs the command `id`, as the registry describes it; the result is a message for the status bar.
    pub fn run(&mut self, id: &str, params: &serde_json::Value) -> Result<String, String> {
        let r = cmd::run(self, id, params);
        self.follow_picture();
        r
    }

    /// Notices a changed picture (a measurement with local parameters added, moved, changed or removed): it is
    /// composed again, and a range following the image follows it.
    pub(crate) fn follow_picture(&mut self) {
        self.follow_climate();
        let key = self.doc.as_ref().map(|d| self.picture_key(d));
        if key == self.drawn {
            return;
        }
        self.drawn = key;
        if self.view.auto_range
            && let Some(r) = self.fitted_range()
        {
            self.view.range = r;
        }
        self.invalidate();
    }

    /// The range that follows the image: its coldest to its hottest temperature (with a file compared, over both,
    /// so a colour is the same temperature on either side). Half a degree each way when they are equal.
    fn fitted_range(&self) -> Option<(f32, f32)> {
        // Either side's alone when the other has no temperatures.
        let (lo, hi) = match (self.picture_stats(), self.compared().and_then(Session::picture_stats)) {
            (Some(s), Some(c)) => (s.min.min(c.min), s.max.max(c.max)),
            (Some(s), None) | (None, Some(s)) => (s.min, s.max),
            (None, None) => return None,
        };
        Some(if hi > lo { (lo, hi) } else { (lo - 0.5, hi + 0.5) })
    }

    /// Why the command `id` can't run now (`None`: it can, or there is no such command).
    pub fn disabled_reason(&self, id: &str) -> Option<&'static str> {
        cmd::find(id).and_then(|c| (c.enabled)(self))
    }

    /// [`Session::run`], with the outcome put in [`Session::status`] (`error: …` for a failure).
    pub fn run_reported(&mut self, id: &str, params: &serde_json::Value) -> bool {
        match self.run(id, params) {
            Ok(msg) => {
                if !msg.is_empty() {
                    self.status = msg;
                }
                true
            }
            Err(e) => {
                self.status = format!("error: {e}");
                false
            }
        }
    }

    // ---- Files ----

    /// Opens a file; on failure the open document stays. `list_folder`: also list its folder for browsing.
    pub fn open(&mut self, path: &Path, list_folder: bool) -> Result<String, planck_thermogram::Error> {
        let files = folder::Files::Disk(self.read_guard.clone());
        let t = files.open(path)?;
        Ok(self.show_read(path, t, files, list_folder))
    }

    /// Shows `t`, read already from `path` on disk (its bytes, or the bytes written there, [`Session::poll_stitch`])
    /// through `files`.
    pub(crate) fn show_read(&mut self, path: &Path, t: Thermogram, files: folder::Files, list_folder: bool) -> String {
        // Absolute, so the folder listing and the open file compare equal (after reading: errors name the path as
        // given).
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let folder = if list_folder { folder::list_or_self(&path) } else { vec![path.clone()] };
        let folder = folder.into_iter().filter(|p| *p == path || folder::admitted(&self.read_guard, p)).collect();
        self.files = files;
        self.install(path, t, folder)
    }

    /// Opens files given as bytes with their names (a browser's picked or dropped files): the first by name that
    /// reads is shown, and Previous and Next go through the others as through a folder.
    /// As in a folder, only names with an extension planck opens are kept; a name given twice gets a number.
    pub fn open_files(&mut self, files: Vec<(String, Vec<u8>)>) -> Result<String, String> {
        let opens = |path: &Path| {
            let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
            planck_thermogram::EXTENSIONS.contains(&ext.as_str())
        };
        // Analysis sidecars given with them are kept apart, by name (the last of a name given twice).
        let (sidecars, files): (Vec<_>, Vec<_>) = files
            .into_iter()
            .map(|(name, data)| (PathBuf::from(name), data))
            .partition(|(path, _)| analysis::may_be_sidecar(&path.to_string_lossy()));
        let files: Vec<(PathBuf, Vec<u8>)> = files.into_iter().filter(|(path, _)| opens(path)).collect();
        // A saved analysis given alone is applied to the file shown (the browser's Apply analysis).
        if files.is_empty()
            && self.doc.is_some()
            && let [(name, data)] = sidecars.as_slice()
        {
            if data.len() as u64 > analysis::MAX_LEN {
                return Err(format!("{} is too large", file_name(name)));
            }
            let text = std::str::from_utf8(data).map_err(|_| format!("{}: not a planck analysis (not UTF-8 text)", file_name(name)))?;
            let pair = self.apply_analysis(text).map_err(|e| format!("{}: {e}", file_name(name)))?;
            // Named as given, whatever its name: bytes are not the sidecar on disk, which keeps its state (and the
            // protection a sidecar not read has against a plain save).
            if let Some(doc) = self.doc.as_mut() {
                doc.analysis_from = Some(file_name(name));
            }
            return Ok(format!("Applied the analysis from {}{}{pair}", file_name(name), self.uncertainty_note()));
        }
        let names: Vec<PathBuf> = files.iter().map(|(p, _)| p.clone()).collect();
        let sidecars = analysis::Given::new(sidecars, &names);
        let mut kept: Vec<(PathBuf, Arc<Vec<u8>>)> = Vec::new();
        // Every name given is reserved for its first file, so a number given to a repeat never takes one.
        let mut taken: std::collections::HashSet<PathBuf> = files.iter().map(|(p, _)| p.clone()).collect();
        let mut first: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
        // The next number to try for each name given more than once.
        let mut next: std::collections::HashMap<PathBuf, usize> = std::collections::HashMap::new();
        for (path, data) in files {
            let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
            let mut unique = path.clone();
            if !first.insert(path.clone()) {
                let n = next.entry(path).or_insert(2);
                loop {
                    unique = PathBuf::from(format!("{stem} ({n}).{ext}"));
                    *n += 1;
                    if !taken.contains(&unique) {
                        break;
                    }
                }
            }
            taken.insert(unique.clone());
            kept.push((unique, Arc::new(data)));
        }
        let mut files = kept;
        files.sort_by(|a, b| a.0.cmp(&b.0));
        let source = folder::Files::Memory(Arc::new(files), Arc::new(sidecars));
        let folder::Files::Memory(list, _) = &source else { return Err("no files given".to_owned()) };
        // As a folder search: ordinary images are passed over by their first bytes, and only so many files that
        // fail to open are read in full (in a browser this holds up the page).
        let mut first_error = None;
        let mut failed = 0;
        for (path, data) in list.iter() {
            if !planck_thermogram::probe_bytes(&path.to_string_lossy(), data) {
                // One of planck's maps is passed over, but named for what it is.
                let why = match plain::map_of(std::io::Cursor::new(&data[..])) {
                    Some(m) => format!("{}, not temperatures", m.what()),
                    None => "not a thermogram planck reads".to_owned(),
                };
                first_error.get_or_insert_with(|| format!("{}: {why}", path.display()));
                continue;
            }
            if failed == folder::MAX_FAILED_OPENS {
                let tried = first_error.unwrap_or_default();
                return Err(format!("{tried}; stopped after {failed} files that could not be opened"));
            }
            match source.open(path) {
                Ok(t) => {
                    let folder = list.iter().map(|(p, _)| p.clone()).collect();
                    let path = path.clone();
                    self.files = source.clone();
                    return Ok(self.install(path, t, folder));
                }
                Err(e) => {
                    failed += 1;
                    first_error.get_or_insert_with(|| format!("{}: {e}", path.display()));
                }
            }
        }
        Err(first_error.unwrap_or_else(|| "no thermogram among the files given".to_owned()))
    }

    /// Shows a loaded thermogram; `folder` is its folder's listing for browsing.
    fn install(&mut self, path: PathBuf, t: Thermogram, folder: Vec<PathBuf>) -> String {
        // In a project its files are the folder; a file opened from elsewhere closes it.
        let (path, folder) = match &self.project {
            // As the project names it (`.` and `..` left out), so it is found among the files listed.
            Some(p) if let Some(e) = p.entry(&path) => (e.path.clone(), p.paths()),
            Some(_) => {
                if let Some(p) = self.project.take() {
                    self.left_project_note = self.put_away_project_log(&p);
                }
                (path, folder)
            }
            None => (path, folder),
        };
        if let Some(old) = self.doc.as_mut() {
            old.cancel_fit();
        }
        self.leave_analysis();
        // A file opened another way ends a folder search, and a choice waiting to be opened.
        if let Some(search) = self.search.take() {
            search.cancel.store(true, Ordering::Relaxed);
        }
        self.next_open = None;
        let doc = Doc::new(path, t);
        let msg = match &doc.stats {
            Some(_) => format!("Opened {}", file_name(&doc.path)),
            None => format!("Opened {}: no temperatures in this file", file_name(&doc.path)),
        };
        self.doc = Some(doc);
        // The map as chosen: the file's own parameters may not take the uncertainties where its sidecar's do.
        let map = self.view.uncertainty_map;
        self.repropagate();
        self.folder = folder;
        self.thumbs.set_files(&self.files, &self.folder);
        self.resume = None;
        self.generation = self.generation.wrapping_add(1);
        // Parallax differs from shot to shot: a manual shift belongs to one file.
        self.view.shift = (0.0, 0.0);
        if self.mode_available(self.view.mode).is_err() {
            self.view.mode = Mode::Thermal;
        }
        if self.view.auto_range {
            self.fit_range();
        }
        let file_state = self.snapshot();
        if let Some(doc) = self.doc.as_mut() {
            doc.file_state = file_state;
        }
        let mut applied = self.apply_sidecar_on_open();
        if self.sidecar_state() != analysis::SidecarState::Applied {
            self.mark_saved();
        }
        // A file without a climate of its own takes the sensor log's; the log can give it again, so it doesn't
        // count as a change to save.
        applied += &std::mem::take(&mut self.left_project_note);
        let from_log = self.climate_from_log_on_open();
        if !from_log.is_empty() {
            applied += &from_log;
            self.mark_saved();
        }
        // After the sidecar: its parameters may decide whether the uncertainties propagate.
        if map && self.view.mode == Mode::Thermal && self.doc.as_ref().is_some_and(|d| d.propagation.is_some()) {
            self.view.uncertainty_map = true;
            self.invalidate();
        }
        self.follow_picture();
        msg + &applied + &self.uncertainty_note()
    }

    /// " (no uncertainties: …)" where the uncertainties given can't be propagated for the open file, and " (no
    /// temperatures with their local parameters: …)" naming the measurements those leave none; else empty.
    pub(crate) fn uncertainty_note(&self) -> String {
        let mut note =
            self.doc.as_ref().and_then(|d| d.uncertainty_problem.as_ref()).map(|p| format!(" (no uncertainties: {p})")).unwrap_or_default();
        // Measurements whose local parameters leave them no temperatures (taken, as when set alone, and said).
        let Some(doc) = self.doc.as_ref() else { return note };
        if doc.measurements.iter().all(|m| m.parameters.is_none_or(|p| p.is_empty())) {
            return note;
        }
        let readings = self.readings();
        let none: Vec<String> = (0..doc.measurements.len())
            .filter(|&i| self.local_unusable_in(i, &readings).is_some())
            .filter_map(|i| doc.measurements.get(i).map(planck_thermogram::Measurement::display_label))
            .collect();
        const NAMED: usize = 5;
        if let Some(first) = none.get(..none.len().min(NAMED)) {
            let more = none.len() - first.len();
            if more > 0 {
                note += &format!(" (no temperatures with their local parameters: {} and {more} more)", first.join(", "));
            } else if !first.is_empty() {
                note += &format!(" (no temperatures with their local parameters: {})", first.join(", "));
            }
        }
        note
    }

    /// Why measurement `index`'s local parameters leave it no temperatures where the image's give some (`None` when
    /// they give some, or it has none of its own).
    pub(crate) fn local_unusable(&self, index: usize) -> Option<String> {
        // Only this one read (the others' readings stay as they are).
        let read = self.doc.as_ref()?.measurements.get(index).is_some_and(|m| self.read_by(m).is_some_and(|t| m.read(&t).is_some()));
        self.local_unusable_given(index, read)
    }

    /// [`Session::local_unusable`] with the readings at hand.
    fn local_unusable_in(&self, index: usize, readings: &Readings) -> Option<String> {
        self.local_unusable_given(index, readings.get(index).is_some_and(|r| r.0.is_some()))
    }

    /// [`Session::local_unusable`], given whether the measurement reads a temperature.
    fn local_unusable_given(&self, index: usize, read: bool) -> Option<String> {
        let doc = self.doc.as_ref()?;
        let m = doc.measurements.get(index)?;
        let p = m.parameters.filter(|p| !p.is_empty())?;
        let r = doc.t.metadata.radiometry.filter(|_| doc.t.is_radiometric())?;
        if let Some(problem) = p.applied_to(r).problem() {
            return Some(problem);
        }
        // Possible, yet nothing to read (a reflection brighter than all the object gives, or more than the
        // calibration reaches).
        (!read && m.read(&doc.t).is_some())
            .then(|| "none of its pixels gives a temperature with them (the object's signal falls outside what the calibration converts)".to_owned())
    }

    /// Starts a background search for the next (`delta` = 1) or previous (-1) thermogram in the folder; the result
    /// arrives through [`Session::poll`].
    pub fn step(&mut self, delta: isize) -> Result<String, String> {
        let current = self.doc.as_ref().map(|d| d.path.clone()).ok_or("no file is open")?;
        if self.search.as_ref().is_some_and(|s| s.delta == delta) {
            return Ok(String::new()); // Already searching this way.
        }
        // ← / → are the newest choice, even if their search can't start: what ran before ends, and a file chosen
        // in the strip and waiting is dropped.
        if let Some(search) = self.search.take() {
            search.cancel.store(true, Ordering::Relaxed);
        }
        self.next_open = None;
        let resume = self.resume.clone().filter(|(_, d)| *d == delta).map(|(p, _)| p);
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let (tx, rx) = mpsc::channel();
        let files = self.files.clone();
        // In a project: its files, in its order.
        let listed = self.project.as_ref().map(project::Project::paths);
        background("browse", move || {
            let found = catch_unwind(AssertUnwindSafe(|| folder::search(&files, listed, &current, resume.as_deref(), delta, &flag)))
                .unwrap_or_else(|_| folder::Found::Failed("the folder search stopped unexpectedly".to_owned()));
            let _ = tx.send(found);
        })
        .map_err(|e| format!("cannot start the folder search: {e}"))?;
        let analysis = self.analysis_state();
        self.search = Some(Search { delta, cancel, rx, opening: None, analysis });
        Ok(String::new())
    }

    /// Closes the file shown (`file.close`): nothing is shown and no folder is browsed; an open project stays open.
    /// Its analysis's changes not saved are let go of (the viewer asks first); the view goes back to what it was
    /// before the file's saved analysis was applied, as when another file opens.
    pub fn close_file(&mut self) -> Result<String, String> {
        let doc = self.doc.as_mut().ok_or("no file is open")?;
        doc.cancel_fit();
        let name = file_name(&doc.path);
        self.leave_analysis();
        // A folder search, and a choice waiting to be opened, end with it.
        if let Some(search) = self.search.take() {
            search.cancel.store(true, Ordering::Relaxed);
        }
        self.next_open = None;
        self.doc = None;
        // The file compared with it goes too.
        if self.compared.take().is_some() {
            self.compared_generation = self.compared_generation.wrapping_add(1);
            self.compared_pictures = None;
        }
        self.difference.take();
        self.folder.clear();
        // Nothing of it kept: the files given in a browser, and what was worked out from it.
        self.files = folder::Files::Disk(self.read_guard.clone());
        self.thumbs.set_files(&self.files, &self.folder);
        self.readings.take();
        self.risk.take();
        self.provenance.take();
        self.own.take();
        self.picture.take();
        self.by_emissivity.take();
        self.histogram.take();
        self.saved_lens.take();
        self.resume = None;
        self.generation = self.generation.wrapping_add(1);
        self.view.shift = (0.0, 0.0);
        self.follow_picture();
        Ok(format!("Closed {name}"))
    }

    /// Stops a running folder search.
    pub fn stop_search(&mut self) -> Option<String> {
        let waiting = self.next_open.take().is_some();
        let Some(search) = self.search.take() else { return waiting.then(|| "Opening stopped".to_owned()) };
        search.cancel.store(true, Ordering::Relaxed);
        Some(if search.delta == 0 { "Opening stopped" } else { "Folder search stopped" }.to_owned())
    }

    /// Collects finished background work and starts the parallax fit when what is shown needs it. Returns whether
    /// work is still running (poll again soon).
    pub fn poll(&mut self) -> bool {
        // Stitching first: what a read or search ending in the same poll says (an open that failed, say) is said last,
        // not replaced by the stitching's summary (kept as its news too); and a read still pending then keeps the
        // panorama from replacing the file it opens.
        self.poll_stitch();
        self.poll_search();
        // A choice that waited for an older read: started once that read has ended (its result is dropped).
        if self.opening.load(Ordering::Relaxed) == 0
            && let Some((path, analysis)) = self.next_open.take()
            && let Err(e) = self.start_open(path, analysis)
        {
            self.status = format!("error: {e}");
        }
        self.poll_fit();
        let thumbs = self.thumbs.poll();
        thumbs
            || self.search.is_some()
            || self.next_open.is_some()
            || self.stitch.is_some()
            || matches!(self.doc.as_ref().map(|d| &d.fit), Some(FitJob::Running { .. }))
    }

    fn poll_search(&mut self) {
        let Some(search) = self.search.as_ref() else { return };
        let found = match search.rx.try_recv() {
            Ok(found) => found,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => folder::Found::Failed("the folder search stopped unexpectedly".to_owned()),
        };
        let delta = search.delta;
        let changed = self.search.take().is_some_and(|s| s.analysis != self.analysis_state());
        // A newer choice waits: what this read gave is dropped, and the poll goes on to open that one.
        if delta == 0 && self.next_open.is_some() {
            return;
        }
        let note = |skipped: usize| {
            if skipped > 0 { format!(" (skipped {skipped} file{} planck cannot open)", if skipped == 1 { "" } else { "s" }) } else { String::new() }
        };
        match found {
            // The analysis shown was changed while this file was read: it stays, and the file read is dropped (the
            // window asked about changes made before the read began).
            folder::Found::Opened { path, .. } if changed => {
                self.status = format!(
                    "{} not opened: the analysis shown changed while it was read (save it, or open it again to let the change go)",
                    file_name(&path)
                );
            }
            folder::Found::Opened { path, t, folder, skipped } => {
                let msg = self.install(path, *t, folder);
                self.status = format!("{msg}{}", note(skipped));
            }
            folder::Found::Limit { last, folder, checked, skipped } => {
                self.folder = folder;
                self.thumbs.set_files(&self.files, &self.folder);
                self.resume = Some((last, delta));
                let way = if delta < 0 { "earlier" } else { "later" };
                self.status = format!("No {way} thermogram in the next {checked} files{}; press again to search further", note(skipped));
            }
            folder::Found::End { folder, skipped } => {
                self.folder = folder;
                self.thumbs.set_files(&self.files, &self.folder);
                self.resume = None;
                let first = delta < 0;
                self.status = format!("{} thermogram in the folder{}", if first { "First" } else { "Last" }, note(skipped));
            }
            // The previous list and any search position stay, so another try can work.
            folder::Found::Failed(e) => self.status = format!("error: {e}"),
        }
    }

    // ---- View ----

    pub fn mode_available(&self, mode: Mode) -> Result<(), &'static str> {
        let Some(doc) = self.doc.as_ref() else { return if mode == Mode::Thermal { Ok(()) } else { Err("no file is open") } };
        match mode {
            Mode::Thermal => Ok(()),
            Mode::Visible if doc.t.visible.is_none() => Err("This file has no visible-light photo"),
            Mode::Overlay if doc.stored_geometry.is_none() => Err("This file has no photo alignment"),
            _ => Ok(()),
        }
    }

    pub fn set_mode(&mut self, mode: Mode) -> Result<String, String> {
        self.mode_available(mode)?;
        // The uncertainty map shows in the Thermal view only: another view shows temperatures again.
        if mode != self.view.mode || (mode != Mode::Thermal && self.view.uncertainty_map) {
            self.view.mode = mode;
            self.view.uncertainty_map &= mode == Mode::Thermal;
            self.invalidate();
        }
        Ok(String::new())
    }

    pub fn set_palette(&mut self, palette: Palette) {
        if palette != self.view.palette {
            self.view.palette = palette;
            self.thumbs.set_palette(palette);
            self.invalidate();
        }
    }

    pub fn set_unit(&mut self, unit: Unit) {
        self.view.unit = unit;
    }

    pub fn set_interpolate(&mut self, on: bool) {
        if on != self.view.interpolate {
            self.view.interpolate = on;
            self.invalidate();
        }
    }

    pub fn set_mark_extremes(&mut self, on: bool) {
        self.view.mark_extremes = on;
    }

    /// Edge strength, 0..1.
    pub fn set_edges(&mut self, edges: f32) -> Result<String, String> {
        if !(0.0..=1.0).contains(&edges) {
            return Err(format!("edge strength {} % is outside 0..100 %", edges * 100.0));
        }
        if edges != self.view.edges {
            self.view.edges = edges;
            self.invalidate();
        }
        Ok(String::new())
    }

    /// The range follows the image again.
    pub fn fit_range(&mut self) {
        self.view.auto_range = true;
        self.view.climate_range = false;
        if let Some(r) = self.fitted_range() {
            self.view.range = r;
        }
        self.invalidate();
    }

    // ---- Colours ----

    /// Where the colours step, °C, ascending: none when smooth; the breaks placed by hand, else even over the
    /// range.
    pub fn breaks(&self) -> Vec<f32> {
        match (&self.breaks, self.view.colours) {
            (_, 0) => Vec::new(),
            (Some(b), _) => b.clone(),
            // (A range narrowed afterwards to a few floats gives equal ones: their bands are empty, the count stays.)
            (None, n) => palette::even_breaks(self.view.range.0, self.view.range.1, usize::from(n)),
        }
    }

    /// Whether the breaks were placed by hand (they stay where they are when the range changes).
    pub fn breaks_placed(&self) -> bool {
        self.view.colours > 0 && self.breaks.is_some()
    }

    /// `n` colours: 0 smooth, else 2 to [`palette::MAX_COLOURS`]. Breaks placed by hand are kept: for each colour
    /// more the widest band is split at its middle, for each colour fewer the narrowest merges with a neighbour.
    pub fn set_colours(&mut self, n: usize) -> Result<String, String> {
        check_colours(n)?;
        #[allow(clippy::cast_possible_truncation)] // at most 64
        let n8 = n as u8;
        let (lo, hi) = (self.view.range.0.min(self.view.range.1), self.view.range.0.max(self.view.range.1));
        if n == 0 {
            self.breaks = None;
        } else if self.breaks.is_none() {
            // Even: each break a different number strictly inside the range.
            let even = palette::even_breaks(lo, hi, n);
            let inside = even.iter().all(|&b| lo < b && b < hi);
            if !inside || even.windows(2).any(|w| w.first() >= w.get(1)) {
                return Err(format!("the range is too narrow for {n} colours"));
            }
        } else if let Some(placed) = &self.breaks {
            // Worked out on a copy: a range too narrow to split leaves everything as it was.
            let mut breaks = placed.clone();
            while breaks.len() + 1 < n {
                if !split_widest(&mut breaks, lo, hi) {
                    return Err(format!("the range is too narrow for {n} colours"));
                }
            }
            while breaks.len() + 1 > n {
                merge_narrowest(&mut breaks, lo, hi);
            }
            self.breaks = Some(breaks);
        }
        if n8 != self.view.colours {
            self.view.colours = n8;
            self.invalidate();
        }
        Ok(String::new())
    }

    /// Breaks placed by hand, °C (finite, each above the one before; at most [`palette::MAX_COLOURS`]` - 1`): the
    /// colours become one more. They stay where they are when the range changes.
    pub fn set_breaks(&mut self, breaks: &[f32]) -> Result<String, String> {
        if breaks.is_empty() || breaks.len() >= palette::MAX_COLOURS {
            return Err(format!("give 1 to {} breaks", palette::MAX_COLOURS - 1));
        }
        if breaks.iter().any(|b| !b.is_finite()) {
            return Err("the breaks need to be numbers".to_owned());
        }
        if breaks.windows(2).any(|w| w.first() >= w.get(1)) {
            return Err("each break needs to be above the one before".to_owned());
        }
        #[allow(clippy::cast_possible_truncation)] // below 64
        let n = breaks.len() as u8 + 1;
        if self.breaks.as_deref() != Some(breaks) || self.view.colours != n {
            self.breaks = Some(breaks.to_vec());
            self.view.colours = n;
            self.invalidate();
        }
        Ok(String::new())
    }

    /// The breaks spread evenly over the range again (and kept so as the range changes).
    pub fn even_breaks(&mut self) {
        if self.breaks.take().is_some() && self.view.colours > 0 {
            self.invalidate();
        }
    }

    /// Temperatures below `below` and above `above` °C transparent (`None`: off). Refused (nothing changes) when one
    /// isn't finite, or when below isn't under above.
    pub fn set_transparent(&mut self, below: Option<f32>, above: Option<f32>) -> Result<String, String> {
        if below.is_some_and(|v| !v.is_finite()) || above.is_some_and(|v| !v.is_finite()) {
            return Err("a transparency threshold needs a number".to_owned());
        }
        if let (Some(b), Some(a)) = (below, above)
            && b >= a
        {
            return Err(format!("transparent below {b} °C and above {a} °C would leave nothing: below must be under above"));
        }
        if (below, above) != (self.view.below, self.view.above) {
            self.view.below = below;
            self.view.above = above;
            self.invalidate();
        }
        Ok(String::new())
    }

    /// Temperatures in `isotherm`'s band shown in its colour (`None`: off). Refused (nothing changes) for a band
    /// without a bound, with one that isn't finite or reaches 10⁶ °C (a saved analysis couldn't be read back), or
    /// with `from` above `to`.
    pub fn set_isotherm(&mut self, isotherm: Option<Isotherm>) -> Result<String, String> {
        if let Some(i) = isotherm {
            if [i.from, i.to].into_iter().flatten().any(|v| v.abs() >= 1e6) {
                return Err("an isotherm's temperatures need to lie within ±10⁶ °C".to_owned());
            }
            if i.from.is_none() && i.to.is_none() {
                return Err("an isotherm needs a lowest or a highest temperature (or both)".to_owned());
            }
            if !i.is_valid() {
                return Err(match (i.from, i.to) {
                    (Some(f), Some(t)) if f > t => format!("an isotherm from {f} °C to {t} °C is empty: from must not be above to"),
                    _ => "an isotherm's temperatures need numbers".to_owned(),
                });
            }
        }
        if isotherm != self.view.isotherm {
            self.view.isotherm = isotherm;
            self.invalidate();
        }
        Ok(String::new())
    }

    /// The whole colour scale at once (as copied): the range, then `colours` with even breaks or `breaks` placed by
    /// hand, then the transparency and the isotherm. All or nothing: a part refused leaves everything as it was.
    pub fn set_scale(
        &mut self,
        range: (f32, f32),
        steps: Steps,
        below: Option<f32>,
        above: Option<f32>,
        isotherm: Option<Isotherm>,
    ) -> Result<String, String> {
        let (view, breaks) = (self.view, self.breaks.clone());
        let r = self.set_range(range.0, range.1).and_then(|_| match &steps {
            Steps::Even(n) => {
                // Even over the new range: placed breaks of the old one don't carry over (the picture changes even
                // when the count doesn't).
                if self.breaks.take().is_some() {
                    self.invalidate();
                }
                // As copied: also on a range too narrow for that many distinct breaks (some bands then empty, as
                // on screen), which `set_colours` refuses when the count is chosen.
                check_colours(*n)?;
                #[allow(clippy::cast_possible_truncation)] // at most 64
                let n8 = *n as u8;
                if n8 != self.view.colours {
                    self.view.colours = n8;
                    self.invalidate();
                }
                Ok(String::new())
            }
            Steps::Placed(b) => self.set_breaks(b),
        });
        match r.and_then(|_| self.set_transparent(below, above)).and_then(|_| self.set_isotherm(isotherm)) {
            Ok(m) => Ok(m),
            Err(e) => {
                (self.view, self.breaks) = (view, breaks);
                self.invalidate();
                Err(e)
            }
        }
    }

    /// The background a saved JPEG shows where the picture is transparent (see [`Session::export_render`]).
    pub fn set_background(&mut self, rgb: [u8; 3]) {
        self.background = rgb;
    }

    /// A range set by hand, °C. An inverted range (low above high) is allowed: it reverses the palette, as dragging
    /// one field past the other does in the viewer. An empty one (low = high) is refused.
    pub fn set_range(&mut self, lo: f32, hi: f32) -> Result<String, String> {
        if !(lo.is_finite() && hi.is_finite()) {
            return Err("the range needs two numbers".to_owned());
        }
        // As the palette sees it: a span this small shows one colour.
        if (hi - lo).abs() <= f32::EPSILON {
            return Err(format!("range {lo} to {hi} °C is empty"));
        }
        self.view.auto_range = false;
        self.view.climate_range = false;
        if (lo, hi) != self.view.range {
            self.view.range = (lo, hi);
            self.invalidate();
        }
        Ok(String::new())
    }

    fn invalidate(&mut self) {
        if let Some(d) = self.doc.as_mut() {
            d.stale = true;
        }
    }

    // ---- Alignment ----

    /// Whether the photo alignment matters for what is shown.
    pub fn alignment_used(&self) -> bool {
        self.view.mode == Mode::Overlay || (self.view.edges > 0.0 && self.view.mode == Mode::Thermal)
    }

    /// The alignment in use: stored, replaced by the fit when clearly better, plus the manual shift.
    pub fn geometry(&self) -> Option<Geometry> {
        let doc = self.doc.as_ref()?;
        let mut g = doc.stored_geometry?;
        if self.view.auto_align
            && let FitJob::Done(fit) = &doc.fit
            && fit.is_improvement()
        {
            g = fit.geometry;
        }
        Some(g.shifted(self.view.shift.0, self.view.shift.1))
    }

    pub fn set_auto_align(&mut self, on: bool) {
        if on != self.view.auto_align {
            self.view.auto_align = on;
            self.invalidate();
        }
    }

    /// Manual alignment shift, photo pixels.
    pub fn set_shift(&mut self, x: f32, y: f32) -> Result<String, String> {
        if !(x.is_finite() && y.is_finite()) {
            return Err("the shift needs two numbers".to_owned());
        }
        if (x, y) != self.view.shift {
            self.view.shift = (x, y);
            self.invalidate();
        }
        Ok(String::new())
    }

    /// Runs the parallax fit now, on this thread (for scripts and the command line; the viewer's runs in the
    /// background through [`Session::poll`]).
    pub fn fit_now(&mut self) -> Result<Fit, String> {
        let doc = self.doc.as_mut().ok_or("no file is open")?;
        let stored = doc.stored_geometry.ok_or("the file has no visible photo with alignment data")?;
        doc.cancel_fit();
        let result = align::fit(&doc.t, stored, &AtomicBool::new(false)).map_err(|e| e.to_string());
        doc.fit = match &result {
            Ok(fit) => FitJob::Done(*fit),
            Err(e) => FitJob::Failed(e.clone()),
        };
        doc.stale = true;
        result
    }

    /// The automatic fit's result, waited for here when it has not come yet (automatic alignment on, an alignment
    /// stored); a failed fit leaves the stored alignment.
    pub(crate) fn settle_fit(&mut self) {
        let pending = self.doc.as_ref().is_some_and(|d| d.stored_geometry.is_some() && !matches!(d.fit, FitJob::Done(_) | FitJob::Failed(_)));
        if self.view.auto_align && pending {
            let _ = self.fit_now();
        }
    }

    /// Starts the automatic fit when its result is needed (shown, or on the report page), and collects a finished
    /// one.
    fn poll_fit(&mut self) {
        let wanted = self.view.auto_align && (self.alignment_used() || self.report_uses_alignment());
        let Some(doc) = self.doc.as_mut() else { return };
        if let FitJob::Running { rx, .. } = &doc.fit {
            match rx.try_recv() {
                Ok(Ok(fit)) => {
                    let improved = fit.is_improvement();
                    doc.fit = FitJob::Done(fit);
                    if improved {
                        doc.stale = true;
                    }
                }
                Ok(Err(e)) => doc.fit = FitJob::Failed(e),
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => doc.fit = FitJob::Failed("alignment stopped unexpectedly".to_owned()),
            }
            return;
        }
        if !wanted || !matches!(doc.fit, FitJob::NotNeeded) {
            return;
        }
        let Some(start) = doc.stored_geometry else { return };
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let t = doc.t.clone();
        let flag = Arc::clone(&cancel);
        let spawned = background("align", move || {
            let result = catch_unwind(AssertUnwindSafe(|| align::fit(&t, start, &flag)))
                .map_err(|_| "internal error during alignment".to_owned())
                .and_then(|r| r.map_err(|e| e.to_string()));
            let _ = tx.send(result);
        });
        doc.fit = match spawned {
            Ok(_) => FitJob::Running { cancel, rx },
            Err(e) => FitJob::Failed(format!("cannot start alignment: {e}")),
        };
    }

    // ---- Uncertainty ----

    /// The standard uncertainties assumed for the measurement parameters.
    pub fn uncertainties(&self) -> &Uncertainties {
        &self.uncertainties
    }

    /// Assumes these standard uncertainties for the measurement parameters, for this file and the next; all 0
    /// gives none. Refused, and nothing changes, if they can't be propagated for the open file.
    pub fn set_uncertainties(&mut self, u: Uncertainties) -> Result<String, String> {
        if let Some(p) = u.problem() {
            return Err(p);
        }
        // Propagated once: refused as a whole, or installed.
        let propagation = match self.doc.as_ref() {
            Some(doc) => uncertainty::propagate(&doc.t, &u).map_err(|e| problem_text(&e))?,
            None => None,
        };
        self.uncertainties = u;
        // The file compared reads with them too; where they can't be propagated for it, it has none (and the
        // reason), as when it opens with them.
        if let Some(side) = self.compared.as_deref_mut() {
            side.uncertainties = u;
            side.repropagate();
        }
        if let Some(doc) = self.doc.as_mut() {
            (doc.propagation, doc.uncertainty_problem) = (propagation, None);
            if doc.propagation.is_none() {
                self.view.uncertainty_map = false;
            }
        }
        self.invalidate();
        let given = u.given();
        let acting = self.doc.as_ref().and_then(|d| d.propagation.as_ref()).map_or_else(|| given.clone(), |p| p.inputs().to_vec());
        Ok(if given.is_empty() {
            "No uncertainties: temperatures are shown without".to_owned()
        } else {
            let names: Vec<&str> = acting.iter().map(|(i, _)| i.label()).collect();
            let mut msg = format!("Uncertainties propagated from the assumed uncertainty of the {}", names.join(", "));
            if acting.len() < given.len() {
                msg += " (the others change nothing in this file)";
            }
            // The file compared, when they can't be propagated for it.
            if let Some((name, problem)) =
                self.compared().and_then(Session::doc).and_then(|d| Some((file_name(&d.path), d.uncertainty_problem.clone()?)))
            {
                msg += &format!("; none for {name}, compared: {problem}");
            }
            msg
        })
    }

    /// Propagates the session's uncertainties to the open file's temperatures again.
    fn repropagate(&mut self) {
        let u = self.uncertainties;
        if let Some(doc) = self.doc.as_mut() {
            (doc.propagation, doc.uncertainty_problem) = match uncertainty::propagate(&doc.t, &u) {
                Ok(p) => (p, None),
                Err(e) => (None, Some(problem_text(&e))),
            };
            if doc.propagation.is_none() {
                self.view.uncertainty_map = false;
            }
        }
        self.invalidate();
    }

    /// Each measurement's reading, and its uncertainties when they are propagated, in the order shown; worked out
    /// again only when the file, its parameters, the measurements or the uncertainties change.
    pub fn readings(&self) -> Readings {
        let Some(doc) = self.doc.as_ref() else { return Readings::from([]) };
        let key = self.readings_key(doc);
        let mut cache = self.readings.borrow_mut();
        if let (Some(k), Some(r)) = (&cache.key, &cache.readings)
            && *k == key
        {
            return Arc::clone(r);
        }
        let readings: Readings = self.read_set(&doc.measurements).into();
        *cache = ReadingsCache { key: Some(key), readings: Some(Arc::clone(&readings)) };
        readings
    }

    /// The readings of measurements `ms` on the open file, each as [`Session::readings`] reads its own: with their
    /// local parameters, and their uncertainties when propagated (none without a file).
    pub(crate) fn read_set(&self, ms: &[Measurement]) -> Vec<(Option<measure::Reading>, Option<ReadingBudget>)> {
        let Some(doc) = self.doc.as_ref() else { return Vec::new() };
        // Those with the same local parameters read from one recomputed image, worked out once in a pass however many
        // other sets there are (taken in order, a pass over more sets than are kept would work out each again).
        let keys: Vec<Option<String>> = ms.iter().map(|m| m.parameters.filter(|p| !p.is_empty()).map(|p| format!("{p:?}"))).collect();
        let mut out: Vec<Option<_>> = vec![None; ms.len()];
        for (i, m) in ms.iter().enumerate() {
            if out.get(i).is_some_and(Option::is_some) {
                continue;
            }
            match (keys.get(i).cloned().flatten(), self.read_by(m)) {
                // With its own parameters: the uncertainties propagated with those, for each with the same.
                (Some(key), Some(ReadBy::Own(o))) => {
                    for (j, n) in ms.iter().enumerate().skip(i) {
                        if let Some(slot) = out.get_mut(j).filter(|s| s.is_none())
                            && keys.get(j).and_then(Option::as_ref) == Some(&key)
                        {
                            *slot = Some((n.read(&o.t), o.propagation.as_ref().and_then(|p| p.reading(n, &o.t))));
                        }
                    }
                }
                (_, by) => {
                    if let Some(slot) = out.get_mut(i) {
                        *slot = Some(match by {
                            Some(ReadBy::Picture(pic)) => (m.read(&pic.t), self.picture_reading_budget(doc, &pic, m)),
                            _ => (m.read(&doc.t), doc.propagation.as_ref().and_then(|p| p.reading(m, &doc.t))),
                        });
                    }
                }
            }
        }
        out.into_iter().map(Option::unwrap_or_default).collect()
    }

    /// The thermogram measurement `m` reads: the image recomputed with its local parameters, kept for the next
    /// time; without them (or where they give no image) the picture, which is the image while no measurement has
    /// local parameters (`None` without a file).
    pub fn read_by(&self, m: &Measurement) -> Option<ReadBy<'_>> {
        match self.own_for(m) {
            Some(o) => Some(ReadBy::Own(o)),
            None => self.picture(),
        }
    }

    /// The image recomputed with measurement `m`'s local parameters, kept for the next time; `None` where it has
    /// none, or they give no image.
    fn own_for(&self, m: &Measurement) -> Option<Arc<Own>> {
        let doc = self.doc.as_ref()?;
        // Another file's are of no more use: let go of at the first read after it is opened, whatever is read.
        self.own.borrow_mut().retain(|(k, _)| k.0 == self.generation);
        let p = m.parameters.filter(|p| !p.is_empty())?;
        // Those that change nothing (a distance without an atmosphere model) read the picture, as none would.
        if !doc.t.metadata.radiometry.is_some_and(|r| acts(&p, &r)) {
            return None;
        }
        let given = self.uncertainties.given();
        let key: OwnKey = (self.generation, radiometry_key(doc.t.metadata.radiometry), format!("{p:?}"), given.clone());
        let mut kept = self.own.borrow_mut();
        if let Some(at) = kept.iter().position(|(k, _)| *k == key) {
            // The newest again, so those in use stay while others go.
            let hit = kept.remove(at);
            let own = Arc::clone(&hit.1);
            kept.push(hit);
            return Some(own);
        }
        let t = doc.t.with_parameters(&p)?;
        // Propagated whenever uncertainties are given: its own parameters may allow it where the image's don't.
        let propagation = if given.is_empty() { None } else { uncertainty::propagate(&t, &self.uncertainties).ok().flatten().map(Arc::new) };
        let own = Arc::new(Own { t, propagation });
        if kept.len() >= OWN_KEPT {
            kept.remove(0);
        }
        kept.push((key, Arc::clone(&own)));
        Some(own)
    }

    fn picture_key(&self, doc: &Doc) -> PictureKey {
        let r = doc.t.metadata.radiometry.filter(|_| doc.t.is_radiometric());
        let acting = |m: &&Measurement| m.parameters.zip(r).is_some_and(|(p, r)| acts(&p, &r));
        // The mask under the measurements: in turn, so a measurement's local parameters win where both cover a pixel.
        let masked = doc.mask.iter().enumerate().filter(|(_, m)| acting(m)).map(|(i, m)| (Layer::Mask(i), m.clone()));
        let local = doc.measurements.iter().enumerate().filter(|(_, m)| acting(m)).map(|(i, m)| (Layer::Measurement(i), m.clone()));
        let local: Vec<(Layer, Measurement)> = masked.chain(local).collect();
        let image = doc.emissivity.as_ref().filter(|_| r.is_some()).map(|e| e.id);
        (self.generation, radiometry_key(doc.t.metadata.radiometry), local, self.uncertainties.given(), image)
    }

    /// The picture ([`Picture`]): the image while no measurement has local parameters (`None` without a file).
    pub fn picture(&self) -> Option<ReadBy<'_>> {
        let doc = self.doc.as_ref()?;
        let key = self.picture_key(doc);
        if key.2.is_empty() && key.4.is_none() {
            return Some(ReadBy::Image(&doc.t));
        }
        if let Some((k, p)) = self.picture.borrow().as_ref()
            && *k == key
        {
            return Some(p.clone().map_or(ReadBy::Image(&doc.t), ReadBy::Picture));
        }
        // Each in turn, so where several cover a pixel the last one's is taken. Only each set's propagation is kept,
        // one per distinct set: the recomputed images are let go of once their pixels are taken.
        let mut t = doc.t.clone();
        let mut owner = vec![0u16; doc.t.celsius().len()];
        let mut owners: Vec<(Layer, usize)> = Vec::new();
        let mut sets: Vec<String> = Vec::new();
        let mut layers: Vec<Option<Arc<Propagation>>> = Vec::new();
        let w = doc.t.width();
        let h = doc.t.height();
        // First the emissivity image, under the mask and the measurements: its pixels, each with its own emissivity.
        // No uncertainties are propagated for them (one set of parameters per pixel).
        if key.4.is_some()
            && let Some(e) = doc.emissivity.as_deref()
            && let Some(by_image) = self.by_emissivity(doc, e)
        {
            t = (*by_image).clone();
            sets.push(String::new());
            layers.push(None);
            owners.push((Layer::EmissivityImage, 0));
            for (b, v) in owner.iter_mut().zip(&e.image.values) {
                if v.is_finite() {
                    *b = 1;
                }
            }
        }
        // Taken from the key: positions in the list, so a measurement added or removed ahead makes another picture.
        for &(i, ref m) in &key.2 {
            // `i`: the mask region or measurement, as the key holds it.
            let Some(o) = self.own_for(m) else { continue };
            let Ok(by) = u16::try_from(owners.len() + 1) else { break };
            let set = m.parameters.map(|p| format!("{p:?}")).unwrap_or_default();
            // Never the emissivity image's set (empty): a region's parameters are some.
            let k = match sets.iter().position(|s| *s == set) {
                Some(at) => at,
                None => {
                    sets.push(set);
                    layers.push(o.propagation.clone());
                    layers.len() - 1
                }
            };
            owners.push((i, k));
            m.for_each_pixel(&doc.t, |x, y| {
                // A camera's spot or line may reach past the image: those points have no pixel.
                if x >= w || y >= h {
                    return;
                }
                t.take_pixel(&o.t, x, y);
                if let Some(b) = owner.get_mut(y * w + x) {
                    *b = by;
                }
            });
        }
        let picture = (!layers.is_empty()).then(|| {
            let (stats, extremes) = (t.stats(), extremes_of(&t));
            Arc::new(Picture { t, owner, owners, layers, stats, extremes, uncertainty: std::sync::OnceLock::new() })
        });
        *self.picture.borrow_mut() = Some((key, picture.clone()));
        Some(picture.map_or(ReadBy::Image(&doc.t), ReadBy::Picture))
    }

    /// The image read with emissivity image `e`, kept while the file, its parameters and `e` stay ([`Session::picture`]).
    pub(crate) fn by_emissivity(&self, doc: &Doc, e: &emissivity::Emissivities) -> Option<Arc<Thermogram>> {
        let key = (self.generation, radiometry_key(doc.t.metadata.radiometry), e.id);
        if let Some((k, t)) = self.by_emissivity.borrow().as_ref()
            && *k == key
        {
            return Some(Arc::clone(t));
        }
        let t = Arc::new(doc.t.with_emissivity_image(&e.image)?);
        *self.by_emissivity.borrow_mut() = Some((key, Arc::clone(&t)));
        Some(t)
    }

    /// Measurement `m` is read with its local parameters (it has some, and they give an image).
    pub(crate) fn local_image(&self, m: &Measurement) -> bool {
        self.doc.as_ref().and_then(|d| d.t.metadata.radiometry.filter(|_| d.t.is_radiometric())).zip(m.parameters).is_some_and(|(r, p)| acts(&p, &r))
    }

    /// What the readings (and where their parameters come from) depend on.
    pub(crate) fn readings_key(&self, doc: &Doc) -> ReadingsKey {
        (
            self.generation,
            radiometry_key(doc.t.metadata.radiometry),
            (doc.measurements.clone(), doc.mask.clone(), doc.emissivity.as_ref().map(|e| e.id)),
            doc.propagation.as_ref().map(|p| p.inputs().to_vec()),
            self.uncertainties.given(),
        )
    }

    /// The mask regions and measurements (masks first, each by index, ascending) whose parameters the picture reads
    /// some of `m`'s pixels with.
    pub(crate) fn local_owners(&self, m: &Measurement) -> Vec<Layer> {
        let Some(ReadBy::Picture(pic)) = self.picture() else { return Vec::new() };
        let (w, h) = (pic.t.width(), pic.t.height());
        let mut by = std::collections::BTreeSet::new();
        m.for_each_pixel(&pic.t, |x, y| {
            // A camera's spot or line may reach past the image: those points have no pixel.
            if x >= w || y >= h {
                return;
            }
            if let Some(&(i, _)) = pic.owner_at(x, y) {
                by.insert(i);
            }
        });
        by.into_iter().collect()
    }

    /// The uncertainties of a reading on the picture: each pixel's from the parameters it was read with.
    fn picture_reading_budget(&self, doc: &Doc, pic: &Picture, m: &Measurement) -> Option<ReadingBudget> {
        uncertainty::layered_reading(m, &pic.t, |x, y| match pic.local_at(x, y) {
            Some(local) => local.map(|p| (p, &pic.t)),
            None => doc.propagation.as_ref().map(|p| (p, &doc.t)),
        })
    }

    /// The picture's statistics: the image's, with local parameters where measurements have them.
    pub fn picture_stats(&self) -> Option<Stats> {
        match self.picture()? {
            ReadBy::Picture(p) => p.stats,
            _ => self.doc.as_ref()?.stats,
        }
    }

    /// The picture's coldest and hottest pixel.
    pub fn picture_extremes(&self) -> Option<((usize, usize), (usize, usize))> {
        match self.picture()? {
            ReadBy::Picture(p) => p.extremes,
            _ => self.doc.as_ref()?.extremes,
        }
    }

    /// The temperature of the picture's pixel (`x`, `y`), °C: what is shown there.
    pub fn temperature_at(&self, x: usize, y: usize) -> Option<f32> {
        self.picture()?.at(x, y)
    }

    /// The uncertainty of the picture's pixel (`x`, `y`), propagated with the parameters it is read with, where
    /// uncertainties are given.
    pub fn uncertainty_at(&self, x: usize, y: usize) -> Option<uncertainty::Budget> {
        let doc = self.doc.as_ref()?;
        if let Some(ReadBy::Picture(pic)) = self.picture()
            && let Some(local) = pic.local_at(x, y)
        {
            return local?.at(&pic.t, x, y);
        }
        doc.propagation.as_ref()?.at(&doc.t, x, y)
    }

    /// Each pixel's propagated uncertainty, kelvin, row by row (`NaN` where unknown), with the parameters it is read
    /// with, and the top of the map's colour span (the largest, at least a millikelvin); `None` where the image's
    /// uncertainties aren't propagated.
    fn uncertainty_values(&self) -> Option<(Arc<[f32]>, f32)> {
        let doc = self.doc.as_ref()?;
        let p = doc.propagation.as_ref()?;
        let Some(ReadBy::Picture(pic)) = self.picture() else {
            return Some((p.map(&doc.t).into(), p.max().max(1e-3)));
        };
        // Kept with the picture: the map is shown, and its span asked for, every frame.
        pic.uncertainty
            .get_or_init(|| {
                let mut map = p.map(&doc.t);
                let w = doc.t.width().max(1);
                for (i, v) in map.iter_mut().enumerate() {
                    if let Some(local) = pic.local_at(i % w, i / w) {
                        *v = local.and_then(|q| q.combined_at(&pic.t, i % w, i / w)).unwrap_or(f32::NAN);
                    }
                }
                let top = map.iter().copied().filter(|v| v.is_finite()).fold(0.0, f32::max).max(1e-3);
                Some((map.into(), top))
            })
            .clone()
    }

    /// The histogram of measurement `index`'s temperatures, or of the whole image's (`None`), in `bins` bins;
    /// worked out again only when the file, its parameters, that measurement or the bins change. `None` where there
    /// is no temperature to count (or no such measurement).
    pub fn histogram(&self, index: Option<usize>, bins: usize) -> Option<Arc<Histogram>> {
        let doc = self.doc.as_ref()?;
        let m = match index {
            Some(i) => Some(doc.measurements.get(i)?.clone()),
            None => None,
        };
        // The whole image's and a measurement's without local parameters are the picture's.
        // What it reads may be the picture (the whole image's, or a measurement's without acting local parameters).
        let picture = Some(self.picture_key(doc));
        let key: HistogramKey = (self.generation, radiometry_key(doc.t.metadata.radiometry), m, bins, picture);
        let mut cache = self.histogram.borrow_mut();
        if let Some((k, h)) = cache.as_ref()
            && *k == key
        {
            return h.clone();
        }
        let h = match &key.2 {
            Some(m) => self.read_by(m).and_then(|t| m.histogram(&t, bins)),
            None => self.picture().and_then(|t| histogram::image(&t, bins)),
        }
        .map(Arc::new);
        *cache = Some((key, h.clone()));
        h
    }

    /// The uncertainties of measurement `index`'s reading, where uncertainties are given.
    pub fn reading_uncertainty(&self, index: usize) -> Option<ReadingBudget> {
        self.readings().get(index)?.1.clone()
    }

    /// Shows the uncertainty map in the Thermal view, or the temperatures again.
    pub fn set_uncertainty_map(&mut self, on: bool) -> Result<String, String> {
        if on && self.doc.as_ref().is_none_or(|d| d.propagation.is_none()) {
            return Err("give the parameters' uncertainties first (params.uncertainty)".to_owned());
        }
        self.view.uncertainty_map = on;
        if on {
            self.view.mode = Mode::Thermal;
        }
        self.invalidate();
        Ok(if on { "Showing each pixel's propagated uncertainty".to_owned() } else { "Showing temperatures".to_owned() })
    }

    /// The span the uncertainty map's colours cover, kelvin: 0 to the largest uncertainty.
    pub fn uncertainty_map_range(&self) -> Option<(f32, f32)> {
        let p = self.doc.as_ref()?.propagation.as_ref()?;
        match self.picture() {
            // Asked for every frame: the picture's is kept with it, the image's is the propagation's largest.
            Some(ReadBy::Picture(_)) => Some((0.0, self.uncertainty_values()?.1)),
            _ => Some((0.0, p.max().max(1e-3))),
        }
    }

    /// Saves each pixel's propagated standard uncertainty (k = 1, kelvin) as a 32-bit float TIFF; `NaN` where
    /// there is no temperature.
    pub fn export_uncertainty(&mut self, path: &Path) -> Result<String, String> {
        self.refuse_input(path)?;
        match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
            Some("tif" | "tiff") => {}
            _ => return Err("the uncertainty map is saved as .tif or .tiff".to_owned()),
        }
        let bytes = self.uncertainty_bytes()?;
        std::fs::write(path, bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        Ok(format!("Saved {}", path.display()))
    }

    /// The uncertainty map as a 32-bit float TIFF's bytes, as [`Session::export_uncertainty`] writes it.
    pub fn uncertainty_bytes(&self) -> Result<Vec<u8>, String> {
        plain::uncertainty_tiff_bytes(&self.uncertainty_raster()?).map_err(|e| e.to_string())
    }

    fn uncertainty_raster(&self) -> Result<Thermogram, String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        let (values, _) = self.uncertainty_values().ok_or("no uncertainties are given (params.uncertainty)")?;
        Thermogram::new(doc.t.width(), doc.t.height(), values.to_vec(), planck_thermogram::SourceFormat::Tiff).map_err(|e| e.to_string())
    }

    // ---- Picture ----

    /// The overlay for a report: the photo with the thermal image inset where the alignment shown places it (the
    /// stored one, the fit when it has run and is better, the shift), as the view gives its colours (palette,
    /// range, transparency, isotherm), edges and smoothing. Refused for a file without a photo or an alignment.
    pub(crate) fn overlay_composite(&self) -> Result<compose::Composite, String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        if doc.t.visible.is_none() {
            return Err("This file holds no photo".to_owned());
        }
        let geometry = self.geometry().ok_or("This file has no photo alignment")?;
        self.report_composite(Mode::Overlay, Some(geometry))
    }

    /// The thermal image for a report, as the Thermal view shows it: colours, the photo's edges blended in (where
    /// the file is aligned) and smoothing.
    /// (Edges that would make the picture too large are left out, as the view does.)
    pub(crate) fn thermal_composite(&self) -> Result<compose::Composite, String> {
        self.report_composite(Mode::Thermal, self.geometry()).or_else(|_| self.report_composite(Mode::Thermal, None))
    }

    fn report_composite(&self, mode: Mode, geometry: Option<Geometry>) -> Result<compose::Composite, String> {
        let picture = match self.picture() {
            Some(ReadBy::Picture(p)) => Some(p),
            _ => None,
        };
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        let breaks = self.breaks();
        let View { palette, range, edges, interpolate, .. } = self.view;
        let lut = palette.lut_for(&doc.t);
        // The photo's edges as the view has them (worked out here when the view has not needed them yet).
        let made;
        let edge_plane = match (&doc.edge_plane, doc.t.visible.as_deref()) {
            _ if edges <= 0.0 || geometry.is_none() => None,
            (Some(p), _) => Some(p),
            (None, Some(photo)) => {
                made = align::edges(photo);
                Some(&made)
            }
            (None, None) => None,
        };
        let opts = compose::Options {
            mode,
            lut: &lut,
            lo: range.0,
            hi: range.1,
            breaks: &breaks,
            below: self.view.below,
            above: self.view.above,
            isotherm: self.view.isotherm,
            risk: self.shown_risk(),
            edges: if edge_plane.is_some() { edges } else { 0.0 },
            geometry,
            edge_plane,
            interpolate,
        };
        compose::compose(picture.as_ref().map_or(&doc.t, |p| &p.t), &opts).map_err(|e| e.to_string())
    }

    /// Composes the picture again if the settings changed since the last one. `Ok(true)`: a new picture is ready.
    /// On failure the view falls back to the plain thermal picture (rebuilt on the next call) and the error is
    /// returned.
    pub fn update_picture(&mut self) -> Result<bool, String> {
        self.follow_picture();
        let picture = match self.picture() {
            Some(ReadBy::Picture(p)) => Some(p),
            _ => None,
        };
        let map_values = if self.view.uncertainty_map && self.doc.as_ref().is_some_and(|d| d.stale || d.composite.is_none()) {
            self.uncertainty_values()
        } else {
            None
        };
        let geometry = self.geometry();
        let breaks = self.breaks();
        let risk = self.shown_risk();
        let View { mode, edges, palette, range, interpolate, .. } = self.view;
        let Some(doc) = self.doc.as_mut() else { return Ok(false) };
        if !doc.stale && doc.composite.is_some() {
            return Ok(false);
        }
        doc.stale = false;
        if edges > 0.0 && doc.edge_plane.is_none() {
            doc.edge_plane = doc.t.visible.as_deref().map(align::edges);
        }
        let lut = palette.lut_for(&doc.t);
        // The uncertainty map: the same palette over 0 to the largest uncertainty, in the Thermal view alone.
        let map = match (&doc.propagation, map_values) {
            (Some(_), Some((values, top))) => {
                Some((Thermogram::new(doc.t.width(), doc.t.height(), values.to_vec(), planck_thermogram::SourceFormat::Tiff), top))
            }
            _ => None,
        };
        let map_hi = map.as_ref().map_or(1e-3, |m| m.1);
        let map = map.map(|m| m.0);
        let opts = match map {
            Some(_) => compose::Options {
                mode: Mode::Thermal,
                lut: &lut,
                lo: 0.0,
                hi: map_hi,
                breaks: &[],
                below: None,
                above: None,
                isotherm: None,
                risk: None,
                edges: 0.0,
                geometry: None,
                edge_plane: None,
                interpolate,
            },
            None => compose::Options {
                mode,
                lut: &lut,
                lo: range.0,
                hi: range.1,
                breaks: &breaks,
                below: self.view.below,
                above: self.view.above,
                isotherm: self.view.isotherm,
                risk,
                edges: if mode == Mode::Visible { 0.0 } else { edges },
                geometry,
                edge_plane: doc.edge_plane.as_ref(),
                interpolate,
            },
        };
        let composed = match &map {
            Some(Ok(m)) => compose::compose(m, &opts),
            Some(Err(e)) => Err(planck_thermogram::Error::Unsupported(e.to_string())),
            None => compose::compose(picture.as_ref().map_or(&doc.t, |p| &p.t), &opts),
        };
        match composed {
            Ok(c) => {
                doc.composite = Some(c);
                Ok(true)
            }
            Err(e) => {
                // Fall back once: Thermal without edges cannot fail the same way.
                if mode != Mode::Thermal || edges > 0.0 {
                    doc.stale = true;
                }
                self.view.mode = Mode::Thermal;
                if edges > 0.0 && mode == Mode::Thermal {
                    self.view.edges = 0.0;
                }
                Err(e.to_string())
            }
        }
    }

    // ---- Measurements ----

    fn doc_mut(&mut self) -> Result<&mut Doc, String> {
        self.doc.as_mut().ok_or_else(|| "no file is open".to_owned())
    }

    /// Adds measurements after the existing ones, in the order given: each inside the image, named as given (names
    /// checked against the others) or numbered like the viewer numbers them. Named ones get their names before
    /// unnamed ones are numbered, so an unnamed spot can't take the "Sp1" a later named one asks for.
    pub fn add_measurements(&mut self, added: &[(Option<String>, Shape)]) -> Result<String, String> {
        let doc = self.doc_mut()?;
        if doc.measurements.len().saturating_add(added.len()) > MAX_MEASUREMENTS {
            return Err(format!("at most {MAX_MEASUREMENTS} measurements"));
        }
        for (_, shape) in added {
            check_placed(&doc.t, shape)?;
        }
        // Staged at the end of the list, then put back in the order given; nothing changes on an error.
        let file_len = doc.measurements.len();
        let mut n_named = 0;
        let mut ms = std::mem::take(&mut doc.measurements);
        let staged = (|| {
            for (name, shape) in added {
                if let Some(name) = name {
                    ms.push(Measurement { label: String::new(), shape: shape.clone(), parameters: None });
                    let i = ms.len().saturating_sub(1);
                    let label = measure::rename(&ms, i, name).map_err(|e| format!("can't name a measurement {name:?}: {e}"))?;
                    if let Some(m) = ms.last_mut() {
                        m.label = label;
                    }
                    n_named += 1;
                }
            }
            for (name, shape) in added {
                if name.is_none() {
                    let label = measure::next_label(&ms, shape.prefix());
                    ms.push(Measurement { label, shape: shape.clone(), parameters: None });
                }
            }
            Ok::<(), String>(())
        })();
        let mut tail = ms.split_off(file_len.min(ms.len()));
        doc.measurements = ms;
        staged?;
        let mut unnamed = tail.split_off(n_named.min(tail.len())).into_iter();
        let mut named = tail.into_iter();
        let mut names = Vec::new();
        for (name, _) in added {
            let m = if name.is_some() { named.next() } else { unnamed.next() };
            if let Some(m) = m {
                names.push(m.display_label());
                doc.measurements.push(m);
            }
        }
        Ok(if names.is_empty() { String::new() } else { format!("Added {}", names.join(", ")) })
    }

    /// Refused when the analysis, with `added` after its measurements and the one at `replaced` taken out, could
    /// no longer be saved (over [`analysis::MAX_LEN`]): a region's outline may have up to 20 000 corners, so a few
    /// hundred can pass that size, and what was added would be kept but not saved. Checked by the commands that add
    /// measurements and by every reshape (a drag of a traced outline makes its whole corners fractional, longer),
    /// not by [`Session::add_measurements`], which reading alone (`planck-cli inspect`) uses.
    /// Counted from the points, stopping once over: no more work than the size allows.
    pub(crate) fn check_room(&self, added: &[&Shape], replaced: Option<usize>) -> Result<(), String> {
        self.check_room_with(added, replaced, None)
    }

    /// [`Session::check_room`] with the formulas taking `formulas` bytes when saved (as they would after an edit),
    /// or as many as they take now.
    pub(crate) fn check_room_with(&self, added: &[&Shape], replaced: Option<usize>, formulas: Option<u64>) -> Result<(), String> {
        let Some(doc) = self.doc.as_ref() else { return Ok(()) };
        // A shape replaced by one no larger when saved is always taken (a drag, or one made smaller to make room).
        if let Some(old) = replaced.and_then(|i| doc.measurements.get(i)) {
            let before = self.saved_len(&old.shape, u64::MAX);
            let mut after = 0u64;
            for s in added {
                after = after.saturating_add(self.saved_len(s, before.saturating_add(1)));
            }
            if after <= before {
                return Ok(());
            }
        }
        // Counted only past the shortcut above, which a drag mostly takes.
        let formulas = formulas.unwrap_or_else(|| formulas::saved_len(&doc.formulas));
        // The mask's regions are saved too.
        let kept = doc.measurements.iter().enumerate().filter(|&(i, _)| Some(i) != replaced).map(|(_, m)| (m.label.len(), &m.shape));
        let kept = kept.chain(doc.mask.iter().map(|m| (m.label.len(), &m.shape)));
        let shapes: Vec<(usize, &Shape)> = kept.chain(added.iter().map(|&s| (measure::MAX_LABEL * 4, s))).collect();
        let points: usize = shapes.iter().map(|(_, s)| analysis::points_in(s)).sum();
        if points < ROOMY_POINTS && formulas < ROOMY_FORMULAS {
            return Ok(());
        }
        // What isn't measurements (parameters, view, notes) is given room too.
        let limit = analysis::MAX_LEN.saturating_sub(ROOM_FOR_THE_REST);
        let mut bytes = formulas;
        if bytes >= limit {
            return Err(too_large());
        }
        for (label, shape) in shapes {
            bytes = bytes.saturating_add(self.saved_len(shape, limit.saturating_sub(bytes))).saturating_add(label as u64 * 2 + 96);
            if bytes >= limit {
                return Err(too_large());
            }
        }
        Ok(())
    }

    /// [`analysis::saved_len`], remembered for large shapes counted to their end.
    fn saved_len(&self, shape: &Shape, limit: u64) -> u64 {
        let (Shape::Polygon { points } | Shape::Polyline { points }) = shape else { return analysis::saved_len(shape, limit) };
        if points.len() < 64 {
            return analysis::saved_len(shape, limit);
        }
        let mut h = std::hash::BuildHasher::build_hasher(&self.saved_lens_keys);
        std::hash::Hash::hash(&matches!(shape, Shape::Polygon { .. }), &mut h);
        for &(x, y) in points {
            std::hash::Hash::hash(&(x.to_bits(), y.to_bits()), &mut h);
        }
        let key = (std::hash::Hasher::finish(&h), points.len());
        if let Some(&n) = self.saved_lens.borrow().get(&key) {
            return n;
        }
        let n = analysis::saved_len(shape, limit);
        if n <= limit {
            let mut lens = self.saved_lens.borrow_mut();
            // Those of shapes dragged on or gone are let go now and then.
            if lens.len() >= 4 * MAX_MEASUREMENTS {
                lens.clear();
            }
            lens.insert(key, n);
        }
        n
    }

    /// The shown thermal area, composing the picture first if the settings changed.
    fn current_shown_area(&mut self) -> Result<[f32; 4], String> {
        self.update_picture()?;
        self.doc.as_ref().and_then(Doc::shown_area).ok_or_else(|| NOT_ON_THERMAL.to_owned())
    }

    /// Adds a spot in the middle of the shown thermal area.
    pub fn add_spot_in_view(&mut self) -> Result<String, String> {
        let [x0, y0, x1, y1] = self.current_shown_area()?;
        let shape = Shape::Spot { x: (x0 + x1) / 2.0, y: (y0 + y1) / 2.0 };
        self.check_room(&[&shape], None)?;
        self.add_measurements(&[(None, shape)])
    }

    /// Adds a box half the shown thermal area's width and height, in its middle.
    pub fn add_box_in_view(&mut self) -> Result<String, String> {
        let [x0, y0, x1, y1] = self.current_shown_area()?;
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        let shape = measure::box_between(
            ((3.0 * x0 + x1) / 4.0, (3.0 * y0 + y1) / 4.0),
            ((x0 + 3.0 * x1) / 4.0 - 1.0, (y0 + 3.0 * y1) / 4.0 - 1.0),
            doc.t.width(),
            doc.t.height(),
        )
        .ok_or("the shown area is too small for a box")?;
        self.check_room(&[&shape], None)?;
        self.add_measurements(&[(None, shape)])
    }

    /// Adds the magic wand's region from thermal pixel `(x, y)`: the pixels connected to it by sides within
    /// `tolerance` kelvin of its temperature, as a polygon reading exactly them (`docs/measurements.md`).
    pub fn add_wand(&mut self, x: f64, y: f64, tolerance: f64, name: Option<String>) -> Result<String, String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        regions_fit(&doc.t)?;
        if !(0.0..=MAX_TOLERANCE).contains(&tolerance) {
            return Err(format!("tolerance: 0 to {MAX_TOLERANCE} K"));
        }
        let (w, h) = (doc.t.width(), doc.t.height());
        #[allow(clippy::cast_precision_loss)] // image sizes
        if !(x.is_finite() && y.is_finite() && (0.0..w as f64).contains(&x) && (0.0..h as f64).contains(&y)) {
            return Err(format!("pixel {x},{y} is not on the {w}×{h} image"));
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // on the image
        let (px, py) = (x.floor() as usize, y.floor() as usize);
        #[allow(clippy::cast_possible_truncation)] // bounded above
        // On the temperatures shown (the picture).
        let picture = self.picture().ok_or("no file is open")?;
        let mask = region::wand(&picture, px, py, tolerance as f32).ok_or_else(|| format!("pixel {px},{py} has no temperature"))?;
        let n = mask.count();
        let shape = region::outline(&mask)
            .ok_or_else(|| format!("this region's outline has more than {} corners: try another tolerance or pixel", measure::MAX_CORNERS))?;
        self.check_room(&[&shape], None)?;
        let done = self.add_measurements(&[(name, shape)])?;
        // Rounded: a tolerance typed in a field (f32) reaches here with float noise.
        let shown = (tolerance * 1000.0).round() / 1000.0;
        Ok(format!("{done}: {n} pixels within ±{shown} K of pixel {px},{py}"))
    }

    /// Adds hot (or cold) spots: the regions of pixels connected by sides at or above (at or below) `threshold`
    /// (°C; by default the image's 95th, or 5th, percentile), of `min_pixels` or more, hottest (coldest) first, at
    /// most `count`; each a polygon named `Hot1`, `Hot2`, … (`Cold1`, …).
    pub fn add_spots(&mut self, hot: bool, threshold: Option<f32>, count: usize, min_pixels: usize) -> Result<String, String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        regions_fit(&doc.t)?;
        if !(1..=MAX_SPOTS).contains(&count) {
            return Err(format!("count: 1 to {MAX_SPOTS}"));
        }
        // On the temperatures shown (the picture).
        let picture = self.picture().ok_or("no file is open")?;
        let threshold = match threshold {
            Some(t) if t.is_finite() => t,
            Some(_) => return Err("threshold: a number".to_owned()),
            None => region::percentile(&picture, if hot { 0.95 } else { 0.05 }).ok_or("this image has no temperatures")?,
        };
        let what = if hot { "hot" } else { "cold" };
        let masks = region::spots(&picture, hot, threshold, min_pixels, count);
        if masks.is_empty() {
            let side = if hot { "at or above" } else { "at or below" };
            return Err(format!("no {what} spot of {} pixels or more {side} {threshold:.2} °C", min_pixels.max(1)));
        }
        let prefix = if hot { "Hot" } else { "Cold" };
        let mut named = doc.measurements.clone();
        let mut added = Vec::new();
        let mut too_jagged = 0usize;
        for m in &masks {
            let Some(shape) = region::outline(m) else {
                too_jagged += 1;
                continue;
            };
            let label = measure::next_label(&named, prefix);
            named.push(Measurement { label: label.clone(), shape: shape.clone(), parameters: None });
            added.push((Some(label), shape));
        }
        if added.is_empty() {
            return Err(format!("the {what} spots' outlines have more than {} corners", measure::MAX_CORNERS));
        }
        self.check_room(&added.iter().map(|(_, s)| s).collect::<Vec<_>>(), None)?;
        let done = self.add_measurements(&added)?;
        let skipped = match too_jagged {
            0 => String::new(),
            n => format!("; {n} more left out: their outlines have more than {} corners", measure::MAX_CORNERS),
        };
        Ok(format!("{done} ({what} spots: {threshold:.2} °C or {}{skipped})", if hot { "above" } else { "below" }))
    }

    /// Adds an ellipse in the middle of the shown area, as [`Session::add_box_in_view`] adds a box.
    pub fn add_ellipse_in_view(&mut self) -> Result<String, String> {
        let [x0, y0, x1, y1] = self.current_shown_area()?;
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        let shape = measure::ellipse_between(
            ((3.0 * x0 + x1) / 4.0, (3.0 * y0 + y1) / 4.0),
            ((x0 + 3.0 * x1) / 4.0 - 1.0, (y0 + 3.0 * y1) / 4.0 - 1.0),
            doc.t.width(),
            doc.t.height(),
        )
        .ok_or("the shown area is too small for an ellipse")?;
        self.check_room(&[&shape], None)?;
        self.add_measurements(&[(None, shape)])
    }

    /// Replaces a measurement's shape (moving or resizing it); it stays the kind it is, inside the image.
    pub fn set_shape(&mut self, index: usize, shape: Shape) -> Result<String, String> {
        check_placed(&self.doc_mut()?.t, &shape)?;
        self.drag_shape(index, shape)
    }

    /// [`Session::set_shape`] for a drag on the picture. The caller keeps the shape on the shown image (the
    /// viewer clamps the pointer); there is no placement check, so a camera's box larger than the image still moves
    /// (to the image's edge). Only finite numbers are taken.
    pub fn drag_shape(&mut self, index: usize, shape: Shape) -> Result<String, String> {
        if !shape.is_finite() {
            return Err("a shape needs finite numbers".to_owned());
        }
        self.check_room(&[&shape], Some(index))?;
        let doc = self.doc_mut()?;
        let m = doc.measurements.get_mut(index).ok_or_else(|| format!("no measurement {}", index.saturating_add(1)))?;
        if std::mem::discriminant(&m.shape) != std::mem::discriminant(&shape) {
            return Err(format!("{} is a {}, not a {}", m.display_label(), kind(&m.shape), kind(&shape)));
        }
        // An ellipse or polygon moved or reshaped so that it holds no pixel's centre (a polygon's corners on one
        // line, a tiny ellipse between centres) is not taken: it would read nothing, and a saved analysis holding it
        // would be refused. A camera's ellipse as the file holds it stays acceptable.
        // An ellipse made flat (no width or no height) likewise, as a saved analysis refuses it, unless the file
        // holds one so.
        let flat = |s: &Shape| matches!(*s, Shape::Ellipse { x1, y1, x2, y2 } if x1 == x2 || y1 == y2);
        if flat(&shape) && !doc.t.measurements.iter().any(|f| flat(&f.shape)) {
            return Err("an ellipse needs a width and a height".to_owned());
        }
        if matches!(shape, Shape::Ellipse { .. } | Shape::Polygon { .. }) && !doc.t.measurements.iter().any(|f| f.shape == shape) {
            let mut any = false;
            Measurement { label: String::new(), shape: shape.clone(), parameters: None }.for_each_pixel(&doc.t, |_, _| any = true);
            if !any {
                return Err(format!("a {} needs to hold a pixel's centre", kind(&shape)));
            }
        }
        m.shape = shape;
        Ok(String::new())
    }

    /// Changes measurement `index`'s own parameters, which it reads its temperatures with instead of the image's
    /// (for an object unlike the rest of the scene). Refused, and nothing changes, for a value out of its range, a
    /// distance where the file has no atmosphere model, or a file that holds finished temperatures.
    pub fn set_region_params(&mut self, index: usize, change: &RegionChange) -> Result<String, String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        let m = doc.measurements.get(index).ok_or_else(|| format!("no measurement {}", index.saturating_add(1)))?;
        let Some(r) = doc.t.metadata.radiometry.filter(|_| doc.t.is_radiometric()) else {
            return Err("local parameters need a radiometric file (this one holds temperatures already)".to_owned());
        };
        let mut p = m.parameters.unwrap_or_default();
        if let Some(v) = change.emissivity {
            p.emissivity = v;
        }
        if let Some(v) = change.reflected {
            p.reflected_c = v;
        }
        if let Some(v) = change.distance {
            p.distance_m = v;
        }
        if let Some(problem) = p.problem(&r) {
            return Err(problem);
        }
        let name = m.display_label();
        // The picture stays as it is: only the measurement's readings change.
        if let Some(m) = self.doc.as_mut().and_then(|d| d.measurements.get_mut(index)) {
            m.parameters = (!p.is_empty()).then_some(p);
        }
        if p.is_empty() {
            return Ok(format!("{name} is read with the image's parameters"));
        }
        let mut msg = format!("{name} is read with local {}", region_params_text(&p));
        if let Some(problem) = self.local_unusable(index) {
            msg += &format!(" (no temperatures: {problem})");
        }
        Ok(msg)
    }

    pub fn remove_measurement(&mut self, index: usize) -> Result<String, String> {
        let doc = self.doc_mut()?;
        if index >= doc.measurements.len() {
            return Err(format!("no measurement {}", index.saturating_add(1)));
        }
        let m = doc.measurements.remove(index);
        // Its differences go with it; the others keep their measurements, one place nearer after it.
        let before = doc.differences.len();
        doc.differences = doc.differences.iter().filter_map(|d| d.after_removal(index)).collect();
        let gone = match before - doc.differences.len() {
            0 => String::new(),
            1 => " and its difference".to_owned(),
            n => format!(" and its {n} differences"),
        };
        // And the formulas that use it, or use one that does.
        let formulas = formulas::with(formulas::after_removal(&mut doc.formulas, Some(index), None));
        let gone = if !gone.is_empty() && !formulas.is_empty() { format!("{gone},{formulas}") } else { format!("{gone}{formulas}") };
        // And the alarms that checked only it.
        let alarms = thresholds::after_removal(&mut doc.thresholds, index);
        let gone = if !gone.is_empty() && !alarms.is_empty() { format!("{gone},{alarms}") } else { format!("{gone}{alarms}") };
        Ok(format!("Removed {}{gone}", m.display_label()))
    }

    /// Renames the measurement at `index`. A name another measurement shows, an empty one, or one with control or
    /// invisible characters is refused.
    pub fn rename_measurement(&mut self, index: usize, name: &str) -> Result<String, String> {
        let doc = self.doc_mut()?;
        let label = measure::rename(&doc.measurements, index, name)?;
        let m = doc.measurements.get_mut(index).ok_or_else(|| format!("no measurement {}", index.saturating_add(1)))?;
        let old = m.display_label();
        m.label = label;
        Ok(format!("Renamed {old} to {}", m.display_label()))
    }

    /// The index of the measurement shown as `name` (ignoring case).
    pub fn find_measurement(&self, name: &str) -> Result<usize, String> {
        measure::find(&self.doc.as_ref().ok_or("no file is open")?.measurements, name)
    }

    // ---- Parameters ----

    /// Changes measurement parameters and recomputes the temperatures. Values outside their range are refused;
    /// parameters a file without an atmosphere model ignores (distance, air, humidity) are refused there.
    pub fn set_params(&mut self, p: &ParamsChange) -> Result<String, String> {
        if p.is_empty() {
            return Ok(String::new());
        }
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        let Some(mut r) = doc.t.metadata.radiometry.filter(|_| doc.t.is_radiometric()) else {
            return Err("measurement parameters need a radiometric file (this one holds temperatures already)".to_owned());
        };
        if !r.models_atmosphere() && (p.distance.is_some() || p.air.is_some() || p.humidity.is_some()) {
            return Err("this file has no atmosphere model: distance, air temperature and humidity would change nothing".to_owned());
        }
        let check = |ok: bool, what: String| if ok { Ok(()) } else { Err(what) };
        if let Some(e) = p.emissivity {
            check((0.01..=1.0).contains(&e), format!("emissivity {e} is outside 0.01..1"))?;
            r.emissivity = e;
        }
        if let Some(d) = p.distance {
            check(d >= 0.0, format!("distance {d} is negative"))?;
            r.distance_m = d;
        }
        if let Some(v) = p.reflected {
            check(v > -273.15, format!("{v} °C is not above absolute zero"))?;
            r.reflected_c = v;
        }
        if let Some(v) = p.air {
            check(v > -273.15, format!("{v} °C is not above absolute zero"))?;
            r.atmosphere_c = v;
        }
        if let Some(h) = p.humidity {
            check((0.0..=100.0).contains(&h), format!("{h} is outside 0..100 %"))?;
            r.humidity = h / 100.0;
        }
        if let Some(w) = p.window_transmission {
            check((0.01..=1.0).contains(&w), format!("window transmission {w} is outside 0.01..1"))?;
            r.window_transmission = w;
        }
        Ok(self.apply_radiometry(r))
    }

    /// Back to the parameters the file holds.
    pub fn reset_params(&mut self) -> Result<String, String> {
        let r = self.doc.as_ref().and_then(|d| d.file_radiometry).ok_or("the file holds no measurement parameters")?;
        Ok(self.apply_radiometry(r))
    }

    fn apply_radiometry(&mut self, r: Radiometry) -> String {
        if let Some(doc) = self.doc.as_mut() {
            doc.t.set_radiometry(r);
            doc.refresh_stats();
        }
        self.repropagate();
        if self.view.auto_range {
            self.fit_range();
        }
        self.invalidate();
        // Pixels outside a calibration table have none under any parameters; the file's notes name them.
        let without = self.doc.as_ref().map_or(0, |d| d.t.without_temperature().saturating_sub(d.t.outside_calibration()));
        let mut msg = match r.problem() {
            None if without == 0 => "Temperatures recomputed".to_owned(),
            None if without == 1 => "Temperatures recomputed (1 pixel has none with these parameters)".to_owned(),
            None => format!("Temperatures recomputed ({without} pixels have none with these parameters)"),
            Some(p) => format!("No temperatures: {p}"),
        };
        if r.problem().is_none()
            && let Some(p) = self.doc.as_ref().and_then(|d| d.uncertainty_problem.as_ref())
        {
            msg += &format!(" (no uncertainties: {p})");
        }
        msg
    }

    // ---- Export ----

    /// Saves the picture as shown (view, palette, range, edges, alignment) as PNG or JPEG, by extension. A PNG keeps
    /// the transparent parts transparent; a JPEG shows the background there (see [`Session::set_background`]).
    pub fn export_render(&mut self, path: &Path) -> Result<String, String> {
        self.refuse_input(path)?;
        self.update_picture()?;
        let c = self.doc.as_ref().and_then(Doc::composite).ok_or("nothing to save")?;
        palette::save_rgba_on(c.width, c.height, c.rgba.clone(), path, self.background).map_err(|e| e.to_string())?;
        Ok(format!("Saved {}", path.display()))
    }

    /// Saves the temperatures in `format`, or by extension when `None`: .tif/.tiff as 32-bit float °C, .png as
    /// 16-bit centikelvin, .csv as text in °C.
    pub fn export_temperatures(&mut self, path: &Path, format: Option<TemperatureFormat>) -> Result<String, String> {
        self.refuse_input(path)?;
        self.doc.as_ref().ok_or("no file is open")?;
        let format = match format {
            Some(f) => f,
            None => match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
                Some("png") => TemperatureFormat::Png16,
                Some("tif" | "tiff") => TemperatureFormat::Tiff,
                Some("csv") => TemperatureFormat::Csv(plain::CsvSeparator::Comma),
                _ => return Err("temperatures are exported as .tif, .tiff, .png or .csv".to_owned()),
            },
        };
        // The temperatures shown: local parameters where measurements have them.
        let picture = self.picture().ok_or("no file is open")?;
        match format {
            TemperatureFormat::Png16 => plain::write_png16(&picture, path),
            TemperatureFormat::Tiff => plain::write_tiff(&picture, path),
            TemperatureFormat::Csv(sep) => plain::write_csv(&picture, path, sep),
        }
        .map_err(|e| e.to_string())?;
        Ok(format!("Saved {}", path.display()))
    }

    /// Compares the open file's temperatures, pixel by pixel, with a reference image of the same size: a TIFF or
    /// 16-bit PNG in planck's formats, or a CSV file whose values are in `csv_unit` ([`compare::read_csv`]).
    pub fn compare(&self, reference: &Path, csv_unit: Unit) -> Result<compare::Comparison, String> {
        self.doc.as_ref().ok_or("no file is open")?;
        let ext = reference.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
        let read: fn(&[u8], Unit) -> planck_thermogram::Result<compare::Raster> = match ext.as_deref() {
            Some("tif" | "tiff") => |d, _| plain::read_tiff(d).map(|t| compare::Raster::from(&t)),
            Some("png") => |d, _| plain::read_png16(d).map(|t| compare::Raster::from(&t)),
            Some("csv" | "txt") => compare::read_csv,
            _ => return Err("a reference is a .tif, .tiff, .png, .csv or .txt file".to_owned()),
        };
        let data = read_regular_capped(reference)?;
        let raster = read(&data, csv_unit).map_err(|e| format!("{}: {e}", reference.display()))?;
        compare::compare(&compare::Raster::from(&*self.picture().ok_or("no file is open")?), &raster).map_err(|e| e.to_string())
    }

    /// The temperatures along measurement `index`, a line or polyline ([`measure::profile`]).
    pub fn profile(&self, index: usize) -> Result<Vec<measure::Sample>, String> {
        let doc = self.doc.as_ref().ok_or("no file is open")?;
        let m = doc.measurements.get(index).ok_or_else(|| format!("no measurement {}", index.saturating_add(1)))?;
        let path = m.shape.path().ok_or_else(|| format!("{} is a {}: only lines and polylines have a profile", m.display_label(), kind(&m.shape)))?;
        let t = self.read_by(m).ok_or("no file is open")?;
        Ok(measure::profile(&t, &path))
    }

    /// [`Session::profile`] as CSV: a header, then one row per sample: distance along the path and x, y (thermal
    /// pixels), and the temperature in °C (empty where the pixel has none). The bytes a saved profile holds.
    pub fn profile_csv(&self, index: usize) -> Result<Vec<u8>, String> {
        let mut out = String::from("distance_px,x,y,celsius\n");
        for s in self.profile(index)? {
            let c = s.celsius.map(|c| format!("{c:.3}")).unwrap_or_default();
            out.push_str(&format!("{:.3},{:.3},{:.3},{c}\n", s.distance, s.x, s.y));
        }
        Ok(out.into_bytes())
    }

    /// Writes [`Session::profile_csv`] to `path`.
    pub fn export_profile(&self, index: usize, path: &Path) -> Result<String, String> {
        self.refuse_input(path)?;
        let bytes = self.profile_csv(index)?;
        std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(format!("Saved {}", path.display()))
    }

    /// The picture as shown, encoded as `format`: the bytes [`Session::export_render`] writes (for a browser's
    /// download).
    pub fn render_bytes(&mut self, format: palette::RenderFormat) -> Result<Vec<u8>, String> {
        self.update_picture()?;
        let c = self.doc.as_ref().and_then(Doc::composite).ok_or("nothing to save")?;
        palette::encode_rgba_on(c.width, c.height, c.rgba.clone(), format, self.background).map_err(|e| e.to_string())
    }

    /// The temperatures encoded as `format`: the bytes [`Session::export_temperatures`] writes.
    pub fn temperatures_bytes(&self, format: TemperatureFormat) -> Result<Vec<u8>, String> {
        let picture = self.picture().ok_or("no file is open")?;
        match format {
            TemperatureFormat::Png16 => plain::png16_bytes(&picture),
            TemperatureFormat::Tiff => plain::tiff_bytes(&picture),
            TemperatureFormat::Csv(sep) => plain::csv_bytes(&picture, sep),
        }
        .map_err(|e| e.to_string())
    }

    /// Never write over the thermogram being viewed, a saved analysis (by name or content), or a camera's thermogram
    /// under any name (by content): an error naming which, for a save to `path`. Every save the engine makes checks it; a screen saving bytes of its own calls it too.
    pub fn refuse_input(&self, path: &Path) -> Result<(), String> {
        if let Some(doc) = self.doc.as_ref()
            && planck_thermogram::same_file(path, &doc.path)
        {
            return Err("refusing to overwrite the open thermogram; choose another name".to_owned());
        }
        // Nor the file compared with it (an export, the difference above all, would replace what it was made from).
        if let Some(compared) = self.compared_path()
            && (path == compared.as_path() || planck_thermogram::same_file(path, compared))
        {
            return Err("refusing to overwrite the file compared; choose another name".to_owned());
        }
        // Any saved analysis, by its name: a .json file (this file's or another's, saved beside it or elsewhere by
        // Save Analysis As), before it exists, however the path is spelled (relative, in other case), and also when
        // the name given is a link, or a chain of links, to one (the write would follow them, and create it if it is
        // missing). No other export is JSON (the measurements' statistics, which may be, check their own way:
        // [`Session::refuse_for_json`]). Its own under another name too, if it exists.
        let named =
            destination_names(path).iter().any(|p| p.file_name().is_some_and(|n| n.to_string_lossy().to_ascii_lowercase().ends_with(".json")));
        let own = self.doc.as_ref().is_some_and(|doc| planck_thermogram::same_file(path, &analysis::sidecar_path(&doc.path)));
        if named || own {
            return Err("refusing to write over a .json file (a saved analysis); choose another name".to_owned());
        }
        // A saved analysis under any other name (Save Analysis As takes one without .json too), by what it holds.
        refuse_analysis(path)?;
        // Any other thermogram a camera wrote, by what it holds (whatever its name).
        refuse_camera_file(path)
    }
}

/// Runs `job` on a thread of its own; in a browser, which has none to start, right away on this one (its result
/// arrives through the same channel).
pub(crate) fn background(name: &str, job: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = name;
        job();
        Ok(())
    }
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::Builder::new().name(name.to_owned()).spawn(job).map(|_| ())
}

/// Most measurements an image holds (each is drawn and read every frame; naming them scans the others).
pub const MAX_MEASUREMENTS: usize = 500;

/// Regions are traced only on an image whose sides are at most 2^24 pixels: a polygon's corners are `f32`, which
/// holds every whole number only up to there, so a corner further out would move and the polygon read other pixels.
fn regions_fit(t: &Thermogram) -> Result<(), String> {
    const MAX_SIDE: usize = 1 << 24;
    if t.width().max(t.height()) > MAX_SIDE {
        return Err(format!("regions are found only on images at most {MAX_SIDE} pixels wide and high"));
    }
    Ok(())
}

/// Below this many points in all measurements together, an analysis is far smaller than a sidecar may be (each point
/// takes a few dozen bytes at most), so [`Session::check_room`] doesn't count them.
const ROOMY_POINTS: usize = 100_000;

/// Below this many bytes of formulas as saved, they leave room enough beside [`ROOMY_POINTS`] points of measurements.
const ROOMY_FORMULAS: u64 = 4 << 20;

/// Why an addition or edit is refused by [`Session::check_room`].
fn too_large() -> String {
    format!("the analysis would be too large to save (over {} MiB): remove some measurements or formulas first", analysis::MAX_LEN >> 20)
}

/// Room in a sidecar kept for what isn't measurements, when checking that measurements fit
/// ([`Session::check_room`]).
const ROOM_FOR_THE_REST: u64 = 256 << 10;

/// How temperatures are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemperatureFormat {
    /// 32-bit float TIFF, °C.
    Tiff,
    /// 16-bit grayscale PNG, centikelvin.
    Png16,
    /// CSV text, °C, one image row per line, separated so ([`plain::csv_bytes`]).
    Csv(plain::CsvSeparator),
}

/// A shape to place: inside the image (a line's, polyline's or polygon's every point; a box's, ellipse's or
/// polygon's far edge may be the image's), a box covering at least one
/// whole pixel, and an ellipse or polygon at least one pixel's centre.
pub(crate) fn check_placed(t: &Thermogram, shape: &Shape) -> Result<(), String> {
    let (w, h) = (t.width() as f32, t.height() as f32);
    let on = |x: f32, y: f32| (0.0..w).contains(&x) && (0.0..h).contains(&y);
    let inside = match *shape {
        Shape::Spot { x, y } => on(x, y),
        Shape::Line { x1, y1, x2, y2 } => on(x1, y1) && on(x2, y2),
        Shape::Polyline { ref points } => points.iter().all(|&(x, y)| on(x, y)),
        // A region's corners may lie on the image's far edges, as a box's do.
        Shape::Polygon { ref points } => points.iter().all(|&(x, y)| (0.0..=w).contains(&x) && (0.0..=h).contains(&y)),
        // The origin on a pixel too: a tiny width can round `x + bw` back to `w`.
        Shape::Area { x, y, w: bw, h: bh } => (0.0..w).contains(&x) && (0.0..h).contains(&y) && x + bw <= w && y + bh <= h,
        Shape::Ellipse { .. } => match shape.normalized() {
            Shape::Ellipse { x1, y1, x2, y2 } => (0.0..w).contains(&x1) && (0.0..h).contains(&y1) && x2 <= w && y2 <= h,
            _ => false,
        },
    };
    if !inside {
        let what = match *shape {
            Shape::Spot { x, y } => format!("spot {x},{y}"),
            Shape::Area { x, y, w, h } => format!("box {x},{y},{w},{h}"),
            Shape::Line { x1, y1, x2, y2 } => format!("line {x1},{y1};{x2},{y2}"),
            Shape::Ellipse { x1, y1, x2, y2 } => format!("ellipse {x1},{y1} to {x2},{y2}"),
            Shape::Polyline { .. } => "polyline".to_owned(),
            Shape::Polygon { .. } => "polygon".to_owned(),
        };
        return Err(format!("{what} is not inside the {}×{} image", t.width(), t.height()));
    }
    if let &Shape::Ellipse { x1, y1, x2, y2 } = shape
        && (x1 == x2 || y1 == y2)
    {
        return Err(format!("ellipse {x1},{y1} to {x2},{y2} has no width or no height"));
    }
    if matches!(shape, Shape::Ellipse { .. } | Shape::Polygon { .. }) {
        let mut any = false;
        Measurement { label: String::new(), shape: shape.clone(), parameters: None }.for_each_pixel(t, |_, _| any = true);
        if !any {
            return Err(format!("this {} holds no pixel's centre", kind(shape)));
        }
    }
    // A box reads the pixels from floor(x) to floor(x + w): one inside a single pixel reads none.
    if let &Shape::Area { x, y, w: bw, h: bh } = shape
        && ((x + bw).floor() <= x.floor() || (y + bh).floor() <= y.floor())
    {
        return Err(format!("box {x},{y},{bw},{bh} covers no whole pixel"));
    }
    Ok(())
}

/// Largest magic wand tolerance, kelvin.
pub const MAX_TOLERANCE: f64 = 1000.0;
/// Most hot or cold spots added at once.
pub const MAX_SPOTS: usize = 20;

/// Why measurements can't be added: they go on the thermal image.
pub const NOT_ON_THERMAL: &str = "Measurements are placed on the thermal image: switch to Thermal or Overlay";

/// Measurement parameters to change; `None` keeps the current value.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ParamsChange {
    /// Object emissivity, 0.01..1.
    pub emissivity: Option<f64>,
    /// Object distance, metres.
    pub distance: Option<f64>,
    /// Reflected apparent temperature, °C.
    pub reflected: Option<f64>,
    /// Air temperature, °C.
    pub air: Option<f64>,
    /// Relative humidity, percent.
    pub humidity: Option<f64>,
    /// IR window transmission, 0.01..1.
    pub window_transmission: Option<f64>,
}

impl ParamsChange {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// A change to a measurement's own parameters ([`Session::set_region_params`]): for each, `None` leaves it as it
/// is, `Some(None)` makes it follow the image's again, `Some(Some(v))` gives it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RegionChange {
    /// Object emissivity, 0.01..1.
    pub emissivity: Option<Option<f64>>,
    /// Reflected apparent temperature, °C.
    pub reflected: Option<Option<f64>>,
    /// Object distance, metres.
    pub distance: Option<Option<f64>>,
}

impl RegionChange {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Every one back to the image's.
    pub const IMAGE: RegionChange = RegionChange { emissivity: Some(None), reflected: Some(None), distance: Some(None) };
}

/// A measurement's own parameters in words: "emissivity 0.95, reflected 20 °C".
pub fn region_params_text(p: &RegionParameters) -> String {
    let mut parts = Vec::new();
    if let Some(e) = p.emissivity {
        parts.push(format!("emissivity {e}"));
    }
    if let Some(v) = p.reflected_c {
        parts.push(format!("reflected {v} °C"));
    }
    if let Some(d) = p.distance_m {
        parts.push(format!("distance {d} m"));
    }
    parts.join(", ")
}

pub(crate) fn kind(shape: &Shape) -> &'static str {
    match shape {
        Shape::Spot { .. } => "spot",
        Shape::Area { .. } => "box",
        Shape::Ellipse { .. } => "ellipse",
        Shape::Line { .. } => "line",
        Shape::Polyline { .. } => "polyline",
        Shape::Polygon { .. } => "polygon",
    }
}

/// What an existing destination holds, for the checks before writing over it.
pub(crate) enum Peek {
    /// Nothing there: it may be made.
    Missing,
    /// A folder, pipe or device: not a file that could hold anything to protect (the write fails or goes past it).
    NotFile,
    /// Larger than asked about.
    TooLarge,
    /// There, but it can't be read, so what it holds is unknown.
    Unreadable(String),
    Bytes(Vec<u8>),
}

/// Opens the existing destination `path` (through links) for reading, if it is a plain file: opened without waiting
/// (a pipe put there since the check would block the open), and checked again once open. `None` when there is none
/// there, or no plain file.
fn open_existing(path: &Path) -> Result<Option<(std::fs::File, u64)>, String> {
    let unreadable = |e: std::io::Error| format!("cannot read {} to check it: {e}; choose another name", path.display());
    match std::fs::metadata(path) {
        Ok(m) if !m.is_file() => return Ok(None),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(unreadable(e)),
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    let file = match options.open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(unreadable(e)),
    };
    match file.metadata() {
        Ok(m) if m.is_file() => Ok(Some((file, m.len()))),
        Ok(_) => Ok(None),
        Err(e) => Err(unreadable(e)),
    }
}

/// Reads the existing destination `path` (through links) if it is a plain file of at most `cap` bytes, no further
/// than `cap` ([`open_existing`]).
pub(crate) fn peek(path: &Path, cap: u64) -> Peek {
    use std::io::Read;
    let file = match open_existing(path) {
        Ok(Some((_, len))) if len > cap => return Peek::TooLarge,
        Ok(Some((file, _))) => file,
        // A folder, pipe or device, or nothing.
        Ok(None) => return if std::fs::metadata(path).is_ok() { Peek::NotFile } else { Peek::Missing },
        Err(e) => return Peek::Unreadable(e),
    };
    let mut bytes = Vec::new();
    if let Err(e) = file.take(cap.saturating_add(1)).read_to_end(&mut bytes) {
        return Peek::Unreadable(format!("cannot read {} to check it: {e}; choose another name", path.display()));
    }
    if bytes.len() as u64 > cap { Peek::TooLarge } else { Peek::Bytes(bytes) }
}

/// The file at `path` (through links) is not a camera's thermogram, by what it holds whatever its name (another
/// name for one, a hard link say, would be written over in place): an error if it is, or if it can't be read to
/// tell. planck's own TIFF and 16-bit PNG exports may be written over.
pub(crate) fn refuse_camera_file(path: &Path) -> Result<(), String> {
    let Some((file, len)) = open_existing(path)? else { return Ok(()) };
    match planck_thermogram::is_camera_file(std::io::BufReader::new(file), len) {
        Ok(false) => Ok(()),
        Ok(true) => Err("refusing to write over a camera's thermogram; choose another name".to_owned()),
        // Not told apart: as one that can't be opened to check.
        Err(e) => Err(format!("cannot read {} to check it: {e}; choose another name", path.display())),
    }
}

/// The file at `path` (through links) is not a saved analysis: an error if it is JSON with `"planck": "analysis"`,
/// or if it is there but can't be read to tell. One larger than a save can be (16 MiB) is none.
pub(crate) fn refuse_analysis(path: &Path) -> Result<(), String> {
    let bytes = match peek(path, analysis::MAX_LEN + (1 << 20)) {
        Peek::Missing | Peek::NotFile | Peek::TooLarge => return Ok(()),
        Peek::Unreadable(e) => return Err(e),
        Peek::Bytes(b) => b,
    };
    if bytes.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
        return Ok(());
    }
    if marker(&bytes).as_deref() == Some("analysis") {
        Err("refusing to write over a saved analysis; choose another name".to_owned())
    } else {
        Ok(())
    }
}

/// The `"planck"` field of a JSON object (`"analysis"`, `"measurements"`), read without building the rest: what else
/// the file holds is only checked to be JSON, so a large or deep file costs no more memory than its bytes.
/// A key given more than once counts by its last value, as the analysis loader reads it.
pub(crate) fn marker(bytes: &[u8]) -> Option<String> {
    use serde::de::{IgnoredAny, MapAccess, Visitor};
    struct Marked(Option<String>);
    impl<'de> serde::Deserialize<'de> for Marked {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            struct V;
            impl<'de> Visitor<'de> for V {
                type Value = Marked;
                fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    f.write_str("a JSON object")
                }
                fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Marked, A::Error> {
                    let mut planck = None;
                    while let Some(key) = map.next_key::<std::borrow::Cow<'de, str>>()? {
                        if key == "planck" {
                            // Not a string: as the loader, not a planck file (unless a later one is).
                            planck = map.next_value::<serde_json::Value>()?.as_str().map(str::to_owned);
                        } else {
                            map.next_value::<IgnoredAny>()?;
                        }
                    }
                    Ok(Marked(planck))
                }
            }
            d.deserialize_map(V)
        }
    }
    serde_json::from_slice::<Marked>(bytes).ok()?.0
}

/// The names a write to `path` may land under: the path itself, what it resolves to, and each link on the way when
/// it is a link, or a chain of links (the write follows them, and creates the last if it is missing).
pub(crate) fn destination_names(path: &Path) -> Vec<PathBuf> {
    let mut names = vec![path.to_path_buf()];
    names.extend(std::fs::canonicalize(path));
    let mut hop = path.to_path_buf();
    for _ in 0..40 {
        let Ok(target) = std::fs::read_link(&hop) else { break };
        hop = hop.parent().map_or_else(|| target.clone(), |dir| dir.join(&target));
        names.push(hop.clone());
    }
    names
}

/// The bytes of the plain file at `path`, up to [`planck_thermogram::MAX_FILE_LEN`]: a folder, pipe or device is
/// refused (reading one would block or never end), as is a larger file.
pub(crate) fn read_regular_capped(path: &Path) -> Result<Vec<u8>, String> {
    read_regular_capped_at(path, planck_thermogram::MAX_FILE_LEN)
}

/// As [`read_regular_capped`], at most `cap` bytes: larger refused before it is read.
pub(crate) fn read_regular_capped_at(path: &Path, cap: u64) -> Result<Vec<u8>, String> {
    let io = |e: std::io::Error| format!("{}: {e}", path.display());
    // Reading a FIFO or device would block or never end. Checked first by path, as opening a pipe without a
    // writer blocks too, then on the opened file, which is what is read; the read is capped either way.
    if !std::fs::metadata(path).map_err(io)?.is_file() {
        return Err(format!("{}: not a regular file", path.display()));
    }
    let too_large = |len: String| format!("{}: {len} bytes, larger than {cap} bytes", path.display());
    let file = std::fs::File::open(path).map_err(io)?;
    let meta = file.metadata().map_err(io)?;
    if !meta.is_file() {
        return Err(format!("{}: not a regular file", path.display()));
    }
    if meta.len() > cap {
        return Err(too_large(meta.len().to_string()));
    }
    // Capped also if the file grows meanwhile.
    let mut data = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(file, cap + 1), &mut data).map_err(io)?;
    if data.len() as u64 > cap {
        return Err(too_large("over".to_owned()));
    }
    Ok(data)
}

pub fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
}

/// Colours as a [`View`] keeps them: 0 (smooth) or 2 to [`palette::MAX_COLOURS`].
fn clamp_colours(n: u8) -> u8 {
    match n {
        0 => 0,
        #[allow(clippy::cast_possible_truncation)] // 64
        n => n.clamp(2, palette::MAX_COLOURS as u8),
    }
}

/// The edges of the bands inside `lo..=hi`: the range's ends and the breaks between them.
fn edges(breaks: &[f32], lo: f32, hi: f32) -> Vec<f32> {
    std::iter::once(lo).chain(breaks.iter().map(|b| b.clamp(lo, hi))).chain(std::iter::once(hi)).collect()
}

/// The bands inside `lo..=hi` as (lower edge, upper edge).
fn bands(breaks: &[f32], lo: f32, hi: f32) -> Vec<(f32, f32)> {
    let e = edges(breaks, lo, hi);
    e.iter().copied().zip(e.iter().copied().skip(1)).collect()
}

/// A number of colours the palette can show: 0 (smooth) or 2 to [`palette::MAX_COLOURS`].
pub(crate) fn check_colours(n: usize) -> Result<(), String> {
    if n == 1 || n > palette::MAX_COLOURS {
        return Err(format!("{n} colours: use 0 (smooth) or 2 to {}", palette::MAX_COLOURS));
    }
    Ok(())
}

/// One break more: the widest band (inside `lo..=hi`) split at its middle. `false` when its middle is no number
/// strictly inside it (a band a few floats wide): nothing changes.
fn split_widest(breaks: &mut Vec<f32>, lo: f32, hi: f32) -> bool {
    // Widths and the middle in f64: neither overflows for extreme (finite) ranges.
    let width = |(a, b): &(f32, f32)| f64::from(*b) - f64::from(*a);
    let widest = bands(breaks, lo, hi).into_iter().max_by(|x, y| width(x).total_cmp(&width(y)));
    #[allow(clippy::cast_possible_truncation)] // between two f32
    let middle = widest.map(|(a, b)| ((f64::from(a) + f64::from(b)) / 2.0) as f32).filter(|m| m.is_finite());
    match (widest, middle) {
        (Some((a, b)), Some(m)) if a < m && m < b => {
            breaks.push(m);
            breaks.sort_by(f32::total_cmp);
            true
        }
        _ => false,
    }
}

/// One break fewer: the narrowest band (inside `lo..=hi`) merged with a neighbour (the break on its upper side
/// goes, or the lower one for the top band).
fn merge_narrowest(breaks: &mut Vec<f32>, lo: f32, hi: f32) {
    let narrowest =
        bands(breaks, lo, hi).into_iter().enumerate().min_by(|(_, (a0, a1)), (_, (b0, b1))| (a1 - a0).total_cmp(&(b1 - b0))).map(|(i, _)| i);
    if let Some(i) = narrowest
        && !breaks.is_empty()
    {
        breaks.remove(i.min(breaks.len() - 1));
    }
}

/// An uncertainty refusal as a sentence for the status bar, without the error kind's prefix.
fn problem_text(e: &planck_thermogram::Error) -> String {
    match e {
        planck_thermogram::Error::Unsupported(m) => m.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Removes a test's folder when the test ends, passed or not.
    struct Cleanup(PathBuf);

    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A folder of three thermograms, with the first open; the folder goes when the returned guard does.
    fn session(name: &str) -> (Session, Vec<PathBuf>, Cleanup) {
        // Under WASI (cargo xtask web-parity) there is no temporary folder or process id: the runner names a folder.
        let (base, id) = match std::env::var_os("PLANCK_TEST_TMP") {
            Some(base) => (PathBuf::from(base), 0),
            None => (std::env::temp_dir(), std::process::id()),
        };
        let dir = base.join(format!("planck-engine-unit-{id}-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let guard = Cleanup(dir.clone());
        for (i, n) in ["a.tiff", "b.tiff", "c.tiff"].iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let t = Thermogram::new(4, 3, vec![i as f32; 12], planck_thermogram::SourceFormat::Tiff).unwrap();
            planck_thermogram::plain::write_tiff(&t, &dir.join(n)).unwrap();
        }
        let mut s = Session::new(View::default());
        s.open(&dir.join("a.tiff"), true).unwrap();
        let folder = s.folder().to_vec();
        assert_eq!(folder.len(), 3);
        (s, folder, guard)
    }

    fn settle(s: &mut Session) {
        let start = std::time::Instant::now();
        while s.poll() {
            assert!(start.elapsed() < std::time::Duration::from_secs(60), "never settled");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    #[test]
    fn a_file_chosen_again_while_it_is_read_is_read_once() {
        let (mut s, folder, _dir) = session("again");
        s.open_at(1).unwrap();
        // Held as if b were still being read, whatever its thread does meanwhile.
        s.opening.fetch_add(1, Ordering::Relaxed);
        s.open_at(2).unwrap();
        s.open_at(1).unwrap();
        s.opening.fetch_sub(1, Ordering::Relaxed);
        settle(&mut s);
        assert_eq!(s.doc().unwrap().path, folder[1]);
        assert_eq!(s.reads, 1);
    }

    #[test]
    fn next_drops_a_choice_waiting_to_be_opened() {
        let (mut s, folder, _dir) = session("next");
        s.open_at(2).unwrap();
        s.opening.fetch_add(1, Ordering::Relaxed);
        // While c is read, b is chosen and waits; then → is pressed.
        s.open_at(1).unwrap();
        assert_eq!(s.searching(), Some(0));
        s.run("file.next", &serde_json::json!({})).unwrap();
        assert!(s.next_open.is_none());
        s.opening.fetch_sub(1, Ordering::Relaxed);
        settle(&mut s);
        // → from a is b; c (read before →) and the waiting b are dropped, so b shows by the search, read once.
        assert_eq!(s.doc().unwrap().path, folder[1]);
        assert_eq!(s.reads, 1);
    }

    #[test]
    fn a_choice_waiting_to_be_opened_keeps_a_change_made_after_it() {
        let (mut s, folder, _dir) = session("queued");
        s.open_at(1).unwrap();
        s.opening.fetch_add(1, Ordering::Relaxed);
        // While b is read, c is chosen; then a spot is added to a, which nobody was asked about.
        s.open_at(2).unwrap();
        s.run("measure.add", &serde_json::json!({"items": [{"shape": "1,1", "name": "Here"}]})).unwrap();
        s.opening.fetch_sub(1, Ordering::Relaxed);
        settle(&mut s);
        assert_eq!(s.doc().unwrap().path, folder[0], "{}", s.status);
        assert!(s.unsaved());
    }

    #[test]
    fn a_file_chosen_again_while_it_is_read_takes_the_analysis_shown_then() {
        let (mut s, folder, _dir) = session("again-changed");
        s.open_at(1).unwrap();
        s.opening.fetch_add(1, Ordering::Relaxed);
        s.run("measure.add", &serde_json::json!({"items": [{"shape": "1,1", "name": "Here"}]})).unwrap();
        // The window asked about the change, and it was let go: b is chosen again.
        s.let_go_of_changes();
        s.open_at(1).unwrap();
        s.opening.fetch_sub(1, Ordering::Relaxed);
        settle(&mut s);
        assert_eq!(s.doc().unwrap().path, folder[1], "{}", s.status);
    }

    #[test]
    fn only_the_folders_files_get_thumbnails() {
        let (mut s, folder, _dir) = session("listed");
        let outside = folder[0].parent().unwrap().parent().unwrap().join("elsewhere.tiff");
        assert!(matches!(s.thumbnail(&outside), Some(thumbs::Thumb::Failed(_))));
        assert!(s.thumbnail(&folder[1]).is_none(), "a listed file is asked for");
    }
}
