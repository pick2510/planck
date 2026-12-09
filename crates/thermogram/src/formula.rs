//! Custom formulas: a named number worked out from the measurements' statistics, the file's parameters and the
//! formulas above it, with temperatures in the unit shown. The grammar and rules are in `docs/measurements.md`
//! ("Formulas"); this is their implementation.
//!
//! A formula is kept parsed, every reference resolved to a measurement's or formula's place in its list (or a
//! parameter), so renaming a measurement renames it in every formula. It is shown with the current names
//! ([`Expr::text`]) and saved by places ([`Expr::stored`]); both parse back to the same formula.

use std::collections::HashMap;
use std::fmt::Write as _;

use crate::building::Building;
use crate::measure::{MAX_LABEL, Reading, check_name};
use crate::radiometry::Radiometry;
use crate::size::Size;
use crate::units::Unit;

/// The most tokens (numbers, names, operators, brackets, commas) a formula has. A token count, not a length: the
/// same formula shown with long names, or saved by place, has the same tokens and so always reads back.
pub const MAX_TOKENS: usize = 1000;
/// The most characters read at all: room for [`MAX_TOKENS`] tokens of the longest kind (a name of
/// `measure::MAX_LABEL` characters in quotes, each a doubled `"`) with a space between each.
pub const MAX_TEXT: usize = MAX_TOKENS * (2 * MAX_LABEL + 4);
/// How deep brackets, function calls, signs and powers nest at most.
pub const MAX_DEPTH: usize = 64;
/// The most values `min`, `max` and `avg` take.
pub const MAX_ARGS: usize = 100;

/// Which of a measurement's statistics a formula takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Quantity {
    Max,
    Min,
    Mean,
    Median,
    P5,
    P95,
    /// The standard deviation, a span.
    Std,
    /// The variance, a span squared.
    Var,
    /// How many temperatures were read.
    Pixels,
    /// A line's or polyline's length on the object, metres (none for another shape, or without a size).
    Length,
    /// A region's area on the object, square metres (none for a spot or a line, or without a size).
    Area,
    /// The inside air's relative humidity at the measurement's coldest pixel (the highest it reaches there), per
    /// cent; none without the inside climate (`docs/building.md`).
    SurfaceRh,
    /// The temperature factor at the measurement's coldest pixel (its lowest); none without the outside temperature.
    Frsi,
    /// The share of its temperatures at or below the critical surface temperature, per cent: at risk of mould or
    /// condensation (`docs/building.md`); none without the inside climate.
    AtRisk,
}

impl Quantity {
    pub const ALL: [Quantity; 14] = [
        Quantity::Max,
        Quantity::Min,
        Quantity::Mean,
        Quantity::Median,
        Quantity::P5,
        Quantity::P95,
        Quantity::Std,
        Quantity::Var,
        Quantity::Pixels,
        Quantity::Length,
        Quantity::Area,
        Quantity::SurfaceRh,
        Quantity::Frsi,
        Quantity::AtRisk,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Quantity::Max => "max",
            Quantity::Min => "min",
            Quantity::Mean => "mean",
            Quantity::Median => "median",
            Quantity::P5 => "p5",
            Quantity::P95 => "p95",
            Quantity::Std => "std",
            Quantity::Var => "var",
            Quantity::Pixels => "pixels",
            Quantity::Length => "length",
            Quantity::Area => "area",
            Quantity::SurfaceRh => "surfaceRh",
            Quantity::Frsi => "frsi",
            Quantity::AtRisk => "atRisk",
        }
    }

    pub fn parse(id: &str) -> Option<Quantity> {
        Quantity::ALL.into_iter().find(|q| q.id().eq_ignore_ascii_case(id))
    }

    /// Its value for measurement `index` in `x`: a temperature in the unit, the spread as a span (or its square), the
    /// count as it is, a length or area in metres from the measurement's size (whether or not it has a temperature).
    fn of(self, index: usize, x: &Inputs) -> Option<f64> {
        let size = || x.sizes.get(index).copied().flatten();
        match (self, size()) {
            (Quantity::Length, Some((Size::Length(_), m))) | (Quantity::Area, Some((Size::Area(_), m))) => return Some(m),
            (Quantity::Length | Quantity::Area, _) => return None,
            _ => {}
        }
        let r = x.readings.get(index).copied().flatten()?;
        let (unit, span) = (x.unit, if x.unit == Unit::Fahrenheit { 1.8 } else { 1.0 });
        Some(match self {
            Quantity::Max => temperature(r.max.into(), unit),
            Quantity::Min => temperature(r.min.into(), unit),
            Quantity::Mean => temperature(r.mean.into(), unit),
            Quantity::Median => temperature(r.median.into(), unit),
            Quantity::P5 => temperature(r.p5.into(), unit),
            Quantity::P95 => temperature(r.p95.into(), unit),
            Quantity::Std => f64::from(r.std_dev) * span,
            Quantity::Var => f64::from(r.variance) * span * span,
            Quantity::Pixels => r.pixels as f64,
            Quantity::SurfaceRh => x.building?.climate.surface_humidity_pct(r.min.into())?,
            Quantity::Frsi => x.building?.frsi(r.min.into())?,
            Quantity::AtRisk => x.at_risk.get(index).copied().flatten()?,
            Quantity::Length | Quantity::Area => return None,
        })
    }
}

/// A °C temperature in `unit` (in double precision, unlike [`Unit::from_celsius`]).
fn temperature(c: f64, unit: Unit) -> f64 {
    match unit {
        Unit::Celsius => c,
        Unit::Fahrenheit => c * 1.8 + 32.0,
        Unit::Kelvin => c + 273.15,
    }
}

/// One of the file's parameters, by the names the `params.set` command uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Param {
    Emissivity,
    /// Metres.
    Distance,
    /// A temperature.
    Reflected,
    /// A temperature.
    Air,
    /// Per cent.
    Humidity,
    /// The window's transmission, 0 to 1.
    Window,
    /// A temperature.
    WindowTemperature,
    /// The inside air's temperature, given by hand (`docs/building.md`).
    InsideAir,
    /// The inside air's relative humidity, per cent, given by hand.
    InsideHumidity,
    /// The inside air's dew point, a temperature.
    DewPoint,
    /// The outside air's temperature, given by hand.
    OutsideAir,
}

impl Param {
    /// One of the inside climate's (added in planck 0.3, `outsideAir` in 0.4, so a formula saved before may carry its
    /// name).
    pub fn is_climate(self) -> bool {
        matches!(self, Param::InsideAir | Param::InsideHumidity | Param::DewPoint | Param::OutsideAir)
    }
}

impl Param {
    pub const ALL: [Param; 11] = [
        Param::Emissivity,
        Param::Distance,
        Param::Reflected,
        Param::Air,
        Param::Humidity,
        Param::Window,
        Param::WindowTemperature,
        Param::InsideAir,
        Param::InsideHumidity,
        Param::DewPoint,
        Param::OutsideAir,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Param::Emissivity => "emissivity",
            Param::Distance => "distance",
            Param::Reflected => "reflected",
            Param::Air => "air",
            Param::Humidity => "humidity",
            Param::Window => "window",
            Param::WindowTemperature => "windowTemperature",
            Param::InsideAir => "insideAir",
            Param::InsideHumidity => "insideHumidity",
            Param::DewPoint => "dewPoint",
            Param::OutsideAir => "outsideAir",
        }
    }

    /// The parameter `name` names, ignoring case.
    pub fn parse(name: &str) -> Option<Param> {
        Param::ALL.into_iter().find(|p| p.id().eq_ignore_ascii_case(name))
    }

    /// Its value: the file's parameters' (none without them), or the inside climate's (none without it).
    fn of(self, x: &Inputs) -> Option<f64> {
        let unit = x.unit;
        if let Some(v) = match self {
            Param::InsideAir => Some(x.building.map(|b| temperature(b.climate.air_c, unit))),
            Param::InsideHumidity => Some(x.building.map(|b| b.climate.humidity_pct)),
            Param::DewPoint => Some(x.building.and_then(|b| b.climate.dew_point_c()).map(|t| temperature(t, unit))),
            Param::OutsideAir => Some(x.building.and_then(|b| b.outside_c).map(|t| temperature(t, unit))),
            _ => None,
        } {
            return v;
        }
        let r = x.parameters?;
        Some(match self {
            Param::Emissivity => r.emissivity,
            Param::Distance => r.distance_m,
            Param::Reflected => temperature(r.reflected_c, unit),
            Param::Air => temperature(r.atmosphere_c, unit),
            Param::Humidity => r.humidity * 100.0,
            Param::Window => r.window_transmission,
            Param::WindowTemperature => temperature(r.window_c, unit),
            Param::InsideAir | Param::InsideHumidity | Param::DewPoint | Param::OutsideAir => return None,
        })
    }
}

/// A function a formula can call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Func {
    Abs,
    Sqrt,
    Pow,
    Min,
    Max,
    Avg,
}

impl Func {
    pub const ALL: [Func; 6] = [Func::Abs, Func::Sqrt, Func::Pow, Func::Min, Func::Max, Func::Avg];

    pub fn id(self) -> &'static str {
        match self {
            Func::Abs => "abs",
            Func::Sqrt => "sqrt",
            Func::Pow => "pow",
            Func::Min => "min",
            Func::Max => "max",
            Func::Avg => "avg",
        }
    }

    fn parse(name: &str) -> Option<Func> {
        Func::ALL.into_iter().find(|f| f.id().eq_ignore_ascii_case(name))
    }

    /// How many values it takes, at least and at most.
    fn arity(self) -> (usize, usize) {
        match self {
            Func::Abs | Func::Sqrt => (1, 1),
            Func::Pow => (2, 2),
            Func::Min | Func::Max | Func::Avg => (1, MAX_ARGS),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
}

impl BinOp {
    fn symbol(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Pow => "^",
        }
    }
}

/// A parsed formula: every name resolved.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Number(f64),
    Neg(Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Call(Func, Vec<Expr>),
    /// Measurement `index`'s statistic; `None` as written bare, which is its maximum.
    Measurement {
        index: usize,
        stat: Option<Quantity>,
    },
    /// The formula at `index`, one above.
    Formula(usize),
    Param(Param),
}

/// A name and what it stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ref {
    Measurement(usize),
    Formula(usize),
    Param(Param),
}

/// The names a formula can use: the measurements' shown names, and those of the formulas above it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Scope<'a> {
    pub measurements: &'a [String],
    pub formulas: &'a [String],
    /// The same names indexed ([`Names`], its first formulas those above), to look each name up at once rather
    /// than through every one: for reading many formulas.
    pub names: Option<&'a Names>,
}

impl Scope<'_> {
    /// What `name` stands for: a parameter by its name unless `quoted`, else the one measurement or formula above so
    /// named (ignoring case).
    fn resolve(&self, name: &str, quoted: bool) -> Result<Ref, String> {
        if !quoted && let Some(p) = Param::parse(name) {
            return Ok(Ref::Param(p));
        }
        let key = name.to_lowercase();
        let (ms, fs): (Vec<usize>, Vec<usize>) = match self.names {
            Some(n) => n
                .by_key
                .get(&key)
                .map_or_else(Default::default, |(ms, fs)| (ms.clone(), fs.iter().copied().filter(|&f| f < self.formulas.len()).collect())),
            None => (
                self.measurements.iter().enumerate().filter(|(_, m)| m.to_lowercase() == key).map(|(i, _)| i).collect(),
                self.formulas.iter().enumerate().filter(|(_, f)| f.to_lowercase() == key).map(|(i, _)| i).collect(),
            ),
        };
        match (ms.as_slice(), fs.as_slice()) {
            ([i], []) => Ok(Ref::Measurement(*i)),
            ([], [i]) => Ok(Ref::Formula(*i)),
            ([], []) => Err(format!("no measurement, formula above or parameter named {}", quote(&cut(name)))),
            _ => Err(format!(
                "{} names {} measurements and {} formulas above; write m[i] or f[i] (from 0) for the one meant",
                quote(&cut(name)),
                ms.len(),
                fs.len()
            )),
        }
    }

    /// How a reference is written by name: bare where that reads back as it, quoted where that does, else `None`.
    fn name_of(&self, r: Ref) -> Option<String> {
        let name = match r {
            Ref::Measurement(i) => self.measurements.get(i)?,
            Ref::Formula(i) => self.formulas.get(i)?,
            Ref::Param(p) => return Some(p.id().to_owned()),
        };
        // A name longer than a typed one may be (a label read from a file) goes by place, so that the shown text
        // stays within what a formula may hold.
        if name.chars().count() > MAX_LABEL {
            return None;
        }
        if is_identifier(name) && self.resolve(name, false) == Ok(r) {
            Some(name.clone())
        } else if self.resolve(name, true) == Ok(r) {
            Some(quote(name))
        } else {
            None
        }
    }
}

/// Every measurement's and formula's name, indexed by its lower case, to show many formulas at once
/// ([`Expr::text_in`]): each name is looked up once, not once per reference.
#[derive(Debug, Default)]
pub struct Names {
    measurements: Vec<String>,
    formulas: Vec<String>,
    /// For each name in lower case: the measurements and the formulas so named, in order.
    by_key: HashMap<String, (Vec<usize>, Vec<usize>)>,
}

impl Names {
    pub fn new(measurements: &[String], formulas: &[String]) -> Self {
        let mut by_key: HashMap<String, (Vec<usize>, Vec<usize>)> = HashMap::new();
        for (i, m) in measurements.iter().enumerate() {
            by_key.entry(m.to_lowercase()).or_default().0.push(i);
        }
        for (i, f) in formulas.iter().enumerate() {
            by_key.entry(f.to_lowercase()).or_default().1.push(i);
        }
        Self { measurements: measurements.to_vec(), formulas: formulas.to_vec(), by_key }
    }

    /// Adds a formula's name after the others (as each formula read joins those above the next).
    pub fn push_formula(&mut self, name: &str) {
        self.by_key.entry(name.to_lowercase()).or_default().1.push(self.formulas.len());
        self.formulas.push(name.to_owned());
    }

    /// [`Scope::name_of`] for formula `index` (the formulas above it in scope).
    fn name_of(&self, r: Ref, index: usize) -> Option<String> {
        let name = match r {
            Ref::Measurement(i) => self.measurements.get(i)?,
            Ref::Formula(i) if i < index => self.formulas.get(i)?,
            Ref::Formula(_) => return None,
            Ref::Param(p) => return Some(p.id().to_owned()),
        };
        if name.chars().count() > MAX_LABEL {
            return None;
        }
        let (ms, fs) = self.by_key.get(&name.to_lowercase())?;
        let above: Vec<usize> = fs.iter().copied().filter(|&f| f < index).collect();
        // What the name, quoted, stands for: the one measurement or formula above so named.
        let quoted = match (ms.as_slice(), above.as_slice()) {
            ([i], []) => Ref::Measurement(*i),
            ([], [i]) => Ref::Formula(*i),
            _ => return None,
        };
        if quoted != r {
            None
        } else if is_identifier(name) && Param::parse(name).is_none() {
            Some(name.clone())
        } else {
            Some(quote(name))
        }
    }
}

/// A name as written bare: a letter or `_`, then letters, digits and `_`.
fn is_identifier(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next().is_some_and(|c| c.is_alphabetic() || c == '_') && cs.all(|c| c.is_alphabetic() || c.is_ascii_digit() || c == '_')
}

/// `name` in double quotes, a `"` in it doubled.
fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// The most characters of what was typed (or read from a file) an error message quotes.
pub const QUOTED: usize = 40;

/// `text` as an error quotes it: at most [`QUOTED`] characters, cut short with "…".
fn cut(text: &str) -> String {
    match text.char_indices().nth(QUOTED) {
        Some((at, _)) => format!("{}…", text.get(..at).unwrap_or_default()),
        None => text.to_owned(),
    }
}

/// A number as written: the shorter of the plain and the exponent form, both read back exactly.
fn number_text(v: f64) -> String {
    let plain = format!("{v}");
    let short = format!("{v:?}");
    if plain.len() <= short.len() { plain } else { short }
}

/// A formula's value as shown: four decimals without trailing zeros, in exponent form where that would hide it
/// (from a million up, or below a thousandth).
pub fn format_value(v: f64) -> String {
    if v == 0.0 {
        return "0".to_owned();
    }
    if v.abs() >= 1e6 || v.abs() < 1e-3 {
        return format!("{v:.4e}");
    }
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".to_owned() } else { s.to_owned() }
}

/// What the evaluation reads: the measurements' readings (°C, by place), their sizes on the object (by place: the
/// shape's size and it in metres, `None` without one), the file's parameters (none for a file without them) and the
/// unit temperatures count in.
#[derive(Debug, Clone, Copy)]
pub struct Inputs<'a> {
    pub readings: &'a [Option<Reading>],
    pub sizes: &'a [Option<(Size, f64)>],
    pub parameters: Option<&'a Radiometry>,
    /// The inside climate given by hand, with the outside temperature and limits (`None` without it).
    pub building: Option<&'a Building>,
    /// Each measurement's share at risk, per cent ([`Quantity::AtRisk`]; `None` where it has none).
    pub at_risk: &'a [Option<f64>],
    pub unit: Unit,
}

impl Expr {
    /// Parses `text` with the names in `scope`.
    pub fn parse(text: &str, scope: &Scope) -> Result<Expr, String> {
        if text.chars().count() > MAX_TEXT {
            return Err(format!("a formula has at most {MAX_TEXT} characters"));
        }
        let tokens = lex(text)?;
        if tokens.len() > MAX_TOKENS {
            return Err(format!("a formula has at most {MAX_TOKENS} numbers, names, operators and brackets, not {}", tokens.len()));
        }
        let mut p = Parser { tokens: &tokens, at: 0, scope, depth: 0, end: text.chars().count() + 1 };
        let e = p.sum()?;
        match p.peek() {
            None => Ok(e),
            Some((t, at)) => Err(format!("at character {at}: {} where the formula should end or an operator follow", t.describe())),
        }
    }

    /// The formula as shown: names where they read back the same, quoted where needed, `m[i]` / `f[i]` otherwise.
    pub fn text(&self, scope: &Scope) -> String {
        let mut s = String::new();
        self.write(&mut s, &|r| scope.name_of(r));
        s
    }

    /// The formula as shown among `names` (which hold every measurement and formula) as formula `index` — the same
    /// text as [`Expr::text`] with the formulas above it, the names looked up once for all of them.
    pub fn text_in(&self, names: &Names, index: usize) -> String {
        let mut s = String::new();
        self.write(&mut s, &|r| names.name_of(r, index));
        s
    }

    /// The formula as saved: every measurement as `m[i]` and formula as `f[i]`, which outlast renames.
    pub fn stored(&self) -> String {
        let mut s = String::new();
        self.write(&mut s, &|_| None);
        s
    }

    /// How tightly it binds, as the grammar nests: a sum 1, a product 2, a sign 3, a power 4, the rest 5.
    fn rank(&self) -> u8 {
        match self {
            Expr::Binary(BinOp::Add | BinOp::Sub, ..) => 1,
            Expr::Binary(BinOp::Mul | BinOp::Div, ..) => 2,
            Expr::Neg(_) => 3,
            Expr::Binary(BinOp::Pow, ..) => 4,
            _ => 5,
        }
    }

    /// Writes the formula, each reference as `by_name` names it (`m[i]` / `f[i]` where it gives none).
    fn write(&self, s: &mut String, by_name: &dyn Fn(Ref) -> Option<String>) {
        let sub = |s: &mut String, e: &Expr, at_least: u8| {
            if e.rank() < at_least {
                s.push('(');
                e.write(s, by_name);
                s.push(')');
            } else {
                e.write(s, by_name);
            }
        };
        match self {
            Expr::Number(v) => s.push_str(&number_text(*v)),
            Expr::Neg(e) => {
                s.push('-');
                sub(s, e, 3);
            }
            Expr::Binary(op, a, b) => {
                let (left, right) = match op {
                    BinOp::Add | BinOp::Sub => (1, 2),
                    BinOp::Mul | BinOp::Div => (2, 3),
                    BinOp::Pow => (5, 3),
                };
                sub(s, a, left);
                if *op == BinOp::Pow {
                    s.push('^');
                } else {
                    let _ = write!(s, " {} ", op.symbol());
                }
                sub(s, b, right);
            }
            Expr::Call(f, args) => {
                s.push_str(f.id());
                s.push('(');
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        s.push_str(", ");
                    }
                    a.write(s, by_name);
                }
                s.push(')');
            }
            Expr::Measurement { index, stat } => {
                match by_name(Ref::Measurement(*index)) {
                    Some(n) => s.push_str(&n),
                    None => {
                        let _ = write!(s, "m[{index}]");
                    }
                }
                if let Some(q) = stat {
                    s.push('.');
                    s.push_str(q.id());
                }
            }
            Expr::Formula(index) => match by_name(Ref::Formula(*index)) {
                Some(n) => s.push_str(&n),
                None => {
                    let _ = write!(s, "f[{index}]");
                }
            },
            Expr::Param(p) => s.push_str(p.id()),
        }
    }

    /// Its value: `None` where an input has none (a measurement without a temperature, a parameter the file lacks, a
    /// formula above without a value) or where the arithmetic gives none (a division by zero, the root of a
    /// negative number, an overflow). `formulas` are the values of the formulas above.
    pub fn value(&self, x: &Inputs, formulas: &[Option<f64>]) -> Option<f64> {
        let v = match self {
            Expr::Number(v) => *v,
            Expr::Neg(e) => -e.value(x, formulas)?,
            Expr::Binary(op, a, b) => {
                let (a, b) = (a.value(x, formulas)?, b.value(x, formulas)?);
                match op {
                    BinOp::Add => a + b,
                    BinOp::Sub => a - b,
                    BinOp::Mul => a * b,
                    BinOp::Div if b == 0.0 => return None,
                    BinOp::Div => a / b,
                    BinOp::Pow => a.powf(b),
                }
            }
            Expr::Call(f, args) => {
                let vs = args.iter().map(|a| a.value(x, formulas)).collect::<Option<Vec<f64>>>()?;
                match f {
                    Func::Abs => vs.first()?.abs(),
                    Func::Sqrt => vs.first()?.sqrt(),
                    Func::Pow => vs.first()?.powf(*vs.get(1)?),
                    Func::Min => vs.iter().copied().reduce(f64::min)?,
                    Func::Max => vs.iter().copied().reduce(f64::max)?,
                    Func::Avg => vs.iter().sum::<f64>() / vs.len() as f64,
                }
            }
            Expr::Measurement { index, stat } => stat.unwrap_or(Quantity::Max).of(*index, x)?,
            Expr::Formula(index) => formulas.get(*index).copied().flatten()?,
            Expr::Param(p) => p.of(x)?,
        };
        Some(v).filter(|v| v.is_finite())
    }

    /// The formula with its formula references moved to where `moved` says each formula went: `None` when it uses
    /// one that is gone (`moved[i]` is `None`, or `i` past its end). One walk, however many were taken out.
    pub fn renumbered(&self, moved: &[Option<usize>]) -> Option<Expr> {
        Some(match self {
            Expr::Number(_) | Expr::Param(_) | Expr::Measurement { .. } => self.clone(),
            Expr::Neg(e) => Expr::Neg(Box::new(e.renumbered(moved)?)),
            Expr::Binary(op, a, b) => Expr::Binary(*op, Box::new(a.renumbered(moved)?), Box::new(b.renumbered(moved)?)),
            Expr::Call(f, args) => Expr::Call(*f, args.iter().map(|a| a.renumbered(moved)).collect::<Option<_>>()?),
            Expr::Formula(index) => Expr::Formula((*moved.get(*index)?)?),
        })
    }

    /// Whether it reads a measurement's size (`.length` or `.area`), which is worked out only for formulas that do.
    pub fn uses_size(&self) -> bool {
        match self {
            Expr::Number(_) | Expr::Formula(_) | Expr::Param(_) => false,
            Expr::Measurement { stat, .. } => matches!(stat, Some(Quantity::Length | Quantity::Area)),
            Expr::Neg(e) => e.uses_size(),
            Expr::Binary(_, a, b) => a.uses_size() || b.uses_size(),
            Expr::Call(_, args) => args.iter().any(Expr::uses_size),
        }
    }

    /// Whether it reads a measurement's share at risk (`.atRisk`), which is worked out only for formulas that do.
    pub fn uses_risk(&self) -> bool {
        match self {
            Expr::Number(_) | Expr::Formula(_) | Expr::Param(_) => false,
            Expr::Measurement { stat, .. } => matches!(stat, Some(Quantity::AtRisk)),
            Expr::Neg(e) => e.uses_risk(),
            Expr::Binary(_, a, b) => a.uses_risk() || b.uses_risk(),
            Expr::Call(_, args) => args.iter().any(Expr::uses_risk),
        }
    }

    /// The formula with its references moved for a measurement or formula taken out of its list: `None` when it uses
    /// the one removed, else the places after it one nearer.
    pub fn after_removal(&self, measurement: Option<usize>, formula: Option<usize>) -> Option<Expr> {
        let shift = |i: usize, removed: Option<usize>| match removed {
            Some(r) if i == r => None,
            Some(r) if i > r => Some(i - 1),
            _ => Some(i),
        };
        Some(match self {
            Expr::Number(_) | Expr::Param(_) => self.clone(),
            Expr::Neg(e) => Expr::Neg(Box::new(e.after_removal(measurement, formula)?)),
            Expr::Binary(op, a, b) => {
                Expr::Binary(*op, Box::new(a.after_removal(measurement, formula)?), Box::new(b.after_removal(measurement, formula)?))
            }
            Expr::Call(f, args) => Expr::Call(*f, args.iter().map(|a| a.after_removal(measurement, formula)).collect::<Option<_>>()?),
            Expr::Measurement { index, stat } => Expr::Measurement { index: shift(*index, measurement)?, stat: *stat },
            Expr::Formula(index) => Expr::Formula(shift(*index, formula)?),
        })
    }
}

/// A named formula.
#[derive(Debug, Clone, PartialEq)]
pub struct Formula {
    pub name: String,
    pub expr: Expr,
}

/// Every formula's value, each from the values of those above it.
pub fn values(formulas: &[Formula], x: &Inputs) -> Vec<Option<f64>> {
    let mut out = Vec::with_capacity(formulas.len());
    for f in formulas {
        let v = f.expr.value(x, &out);
        out.push(v);
    }
    out
}

/// Checks `name` as the name of formula `index` among `formulas` (the names of all of them) and returns it trimmed:
/// as a measurement's name ([`check_name`]), not a parameter's, and not another formula's or a measurement's
/// (ignoring case), so that it reads as itself.
pub fn check_formula_name(name: &str, index: usize, formulas: &[String], measurements: &[String]) -> Result<String, String> {
    let name = check_name(name)?;
    if Param::parse(&name).is_some() {
        return Err(format!("{} is a parameter's name", cut(&name)));
    }
    check_names_free(name, index, formulas, measurements)
}

/// [`check_formula_name`] for a formula read from a saved analysis: the name of a parameter added since planck 0.2
/// ([`Param::is_climate`]: `insideAir`, `insideHumidity`, `dewPoint`, `outsideAir`) is kept, so an analysis saved before it was a
/// parameter's still opens. Saved formulas refer to each other by place, so such a name reads back as itself; typed,
/// it is the parameter's, and the formula is written `f[i]` or in quotes. Another parameter's name never was a
/// formula's: refused as when typed.
pub fn check_saved_formula_name(name: &str, index: usize, formulas: &[String], measurements: &[String]) -> Result<String, String> {
    let name = check_name(name)?;
    if Param::parse(&name).is_some_and(|p| !p.is_climate()) {
        return Err(format!("{} is a parameter's name", cut(&name)));
    }
    check_names_free(name, index, formulas, measurements)
}

/// `name` unique among the formulas but `index`, and not a measurement's (ignoring case).
fn check_names_free(name: String, index: usize, formulas: &[String], measurements: &[String]) -> Result<String, String> {
    let key = name.to_lowercase();
    if formulas.iter().enumerate().any(|(i, f)| i != index && f.to_lowercase() == key) {
        return Err(format!("{} is already a formula's name", cut(&name)));
    }
    if measurements.iter().any(|m| m.to_lowercase() == key) {
        return Err(format!("{} is already a measurement's name", cut(&name)));
    }
    Ok(name)
}

/// The first of `F1`, `F2`, … that no formula or measurement has.
pub fn next_name(formulas: &[String], measurements: &[String]) -> String {
    (1usize..)
        .map(|n| format!("F{n}"))
        .find(|n| {
            let key = n.to_lowercase();
            !formulas.iter().chain(measurements).any(|o| o.to_lowercase() == key)
        })
        .unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    Quoted(String),
    /// `m[i]` (`'m'`) or `f[i]` (`'f'`).
    Place(char, usize),
    Sym(char),
}

impl Tok {
    fn describe(&self) -> String {
        match self {
            Tok::Num(v) => format!("the number {}", number_text(*v)),
            Tok::Ident(s) => format!("the name {}", cut(s)),
            Tok::Quoted(s) => format!("the name {}", quote(&cut(s))),
            Tok::Place(k, i) => format!("{k}[{i}]"),
            Tok::Sym(c) => format!("\"{c}\""),
        }
    }
}

/// The tokens and where each starts (characters from 1).
fn lex(text: &str) -> Result<Vec<(Tok, usize)>, String> {
    let cs: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(&c) = cs.get(i) {
        let at = i + 1;
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() || (c == '.' && cs.get(i + 1).is_some_and(char::is_ascii_digit)) {
            let start = i;
            while cs.get(i).is_some_and(char::is_ascii_digit) {
                i += 1;
            }
            if cs.get(i) == Some(&'.') {
                i += 1;
                while cs.get(i).is_some_and(char::is_ascii_digit) {
                    i += 1;
                }
            }
            if matches!(cs.get(i), Some('e' | 'E')) {
                let mut j = i + 1;
                if matches!(cs.get(j), Some('+' | '-')) {
                    j += 1;
                }
                if !cs.get(j).is_some_and(char::is_ascii_digit) {
                    return Err(format!("at character {}: an exponent needs digits", i + 1));
                }
                i = j;
                while cs.get(i).is_some_and(char::is_ascii_digit) {
                    i += 1;
                }
            }
            let s: String = cs.get(start..i).unwrap_or_default().iter().collect();
            let v: f64 = s.parse().map_err(|_| format!("at character {at}: {} is not a number", cut(&s)))?;
            if !v.is_finite() {
                return Err(format!("at character {at}: {} is too large", cut(&s)));
            }
            out.push((Tok::Num(v), at));
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while cs.get(i).is_some_and(|c| c.is_alphabetic() || c.is_ascii_digit() || *c == '_') {
                i += 1;
            }
            let s: String = cs.get(start..i).unwrap_or_default().iter().collect();
            let mut j = i;
            while cs.get(j).is_some_and(|c| c.is_whitespace()) {
                j += 1;
            }
            let kind = s.to_lowercase();
            if (kind == "m" || kind == "f") && cs.get(j) == Some(&'[') {
                let mut k = j + 1;
                while cs.get(k).is_some_and(|c| c.is_whitespace()) {
                    k += 1;
                }
                let digits_at = k;
                while cs.get(k).is_some_and(char::is_ascii_digit) {
                    k += 1;
                }
                let digits: String = cs.get(digits_at..k).unwrap_or_default().iter().collect();
                while cs.get(k).is_some_and(|c| c.is_whitespace()) {
                    k += 1;
                }
                let place = digits
                    .parse::<usize>()
                    .ok()
                    .filter(|_| cs.get(k) == Some(&']'))
                    .ok_or_else(|| format!("at character {at}: {kind}[ is followed by a place in the list (a whole number from 0) and ]"))?;
                out.push((Tok::Place(if kind == "m" { 'm' } else { 'f' }, place), at));
                i = k + 1;
            } else {
                out.push((Tok::Ident(s), at));
            }
        } else if c == '"' {
            let mut s = String::new();
            i += 1;
            loop {
                match cs.get(i) {
                    None => return Err(format!("at character {at}: a name in quotes needs its closing \"")),
                    Some('"') if cs.get(i + 1) == Some(&'"') => {
                        s.push('"');
                        i += 2;
                    }
                    Some('"') => {
                        i += 1;
                        break;
                    }
                    Some(&c) => {
                        s.push(c);
                        i += 1;
                    }
                }
            }
            out.push((Tok::Quoted(s), at));
        } else if "+-*/^(),.".contains(c) {
            out.push((Tok::Sym(c), at));
            i += 1;
        } else {
            let shown = if c.is_control() { format!("U+{:04X}", u32::from(c)) } else { format!("\"{c}\"") };
            return Err(format!("at character {at}: {shown} has no meaning in a formula"));
        }
    }
    Ok(out)
}

/// `"one value"`, `"2 values"`, `"1 to 100 values"`.
fn how_many(lo: usize, hi: usize) -> String {
    match (lo, hi) {
        (1, 1) => "one value".to_owned(),
        (lo, hi) if lo == hi => format!("{lo} values"),
        (lo, hi) => format!("{lo} to {hi} values"),
    }
}

struct Parser<'a> {
    tokens: &'a [(Tok, usize)],
    at: usize,
    scope: &'a Scope<'a>,
    depth: usize,
    /// Where the text ends (characters from 1, one past the last).
    end: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&(Tok, usize)> {
        self.tokens.get(self.at)
    }

    fn is(&self, c: char) -> bool {
        matches!(self.peek(), Some((Tok::Sym(s), _)) if *s == c)
    }

    fn here(&self) -> usize {
        self.peek().map_or(self.end, |(_, at)| *at)
    }

    fn deeper(&mut self) -> Result<(), String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(format!("at character {}: a formula nests at most {MAX_DEPTH} deep", self.here()));
        }
        Ok(())
    }

    fn expect(&mut self, c: char) -> Result<(), String> {
        if self.is(c) {
            self.at += 1;
            Ok(())
        } else {
            Err(match self.peek() {
                Some((t, at)) => format!("at character {at}: \"{c}\" expected, not {}", t.describe()),
                None => format!("\"{c}\" expected at the end"),
            })
        }
    }

    fn sum(&mut self) -> Result<Expr, String> {
        let mut e = self.product()?;
        loop {
            let op = if self.is('+') {
                BinOp::Add
            } else if self.is('-') {
                BinOp::Sub
            } else {
                return Ok(e);
            };
            self.at += 1;
            e = Expr::Binary(op, Box::new(e), Box::new(self.product()?));
        }
    }

    fn product(&mut self) -> Result<Expr, String> {
        let mut e = self.unary()?;
        loop {
            let op = if self.is('*') {
                BinOp::Mul
            } else if self.is('/') {
                BinOp::Div
            } else {
                return Ok(e);
            };
            self.at += 1;
            e = Expr::Binary(op, Box::new(e), Box::new(self.unary()?));
        }
    }

    fn unary(&mut self) -> Result<Expr, String> {
        if !self.is('-') {
            return self.power();
        }
        self.at += 1;
        self.deeper()?;
        let e = Expr::Neg(Box::new(self.unary()?));
        self.depth -= 1;
        Ok(e)
    }

    fn power(&mut self) -> Result<Expr, String> {
        let base = self.primary()?;
        if !self.is('^') {
            return Ok(base);
        }
        self.at += 1;
        self.deeper()?;
        let e = Expr::Binary(BinOp::Pow, Box::new(base), Box::new(self.unary()?));
        self.depth -= 1;
        Ok(e)
    }

    fn primary(&mut self) -> Result<Expr, String> {
        let Some((tok, at)) = self.peek().cloned() else {
            return Err("the formula ends where a value should follow".to_owned());
        };
        self.at += 1;
        match tok {
            Tok::Num(v) => Ok(Expr::Number(v)),
            Tok::Sym('(') => {
                self.deeper()?;
                let e = self.sum()?;
                self.expect(')')?;
                self.depth -= 1;
                Ok(e)
            }
            Tok::Ident(name) if self.is('(') => {
                let f = Func::parse(&name)
                    .ok_or_else(|| format!("at character {at}: {} is no function (abs, sqrt, pow, min, max and avg are)", cut(&name)))?;
                self.at += 1;
                self.deeper()?;
                let mut args = vec![self.sum()?];
                while self.is(',') {
                    self.at += 1;
                    if args.len() >= f.arity().1 {
                        let (lo, hi) = f.arity();
                        return Err(format!("at character {at}: {} takes {}, not more", f.id(), how_many(lo, hi)));
                    }
                    args.push(self.sum()?);
                }
                self.expect(')')?;
                self.depth -= 1;
                let (lo, hi) = f.arity();
                if args.len() < lo || args.len() > hi {
                    return Err(format!("at character {at}: {} takes {}, not {}", f.id(), how_many(lo, hi), args.len()));
                }
                Ok(Expr::Call(f, args))
            }
            Tok::Ident(name) => self.reference(self.scope.resolve(&name, false).map_err(|e| format!("at character {at}: {e}"))?, at),
            Tok::Quoted(name) => self.reference(self.scope.resolve(&name, true).map_err(|e| format!("at character {at}: {e}"))?, at),
            Tok::Place('m', i) => {
                if i >= self.scope.measurements.len() {
                    return Err(format!("at character {at}: there is no measurement m[{i}] (they count from 0)"));
                }
                self.reference(Ref::Measurement(i), at)
            }
            Tok::Place(_, i) => {
                if i >= self.scope.formulas.len() {
                    return Err(format!("at character {at}: f[{i}] is no formula above this one (they count from 0)"));
                }
                self.reference(Ref::Formula(i), at)
            }
            t => Err(format!("at character {at}: {} where a value should be", t.describe())),
        }
    }

    /// A reference, and the statistic after a measurement's.
    fn reference(&mut self, r: Ref, at: usize) -> Result<Expr, String> {
        let stat = if self.is('.') {
            self.at += 1;
            let Some((Tok::Ident(id), id_at)) = self.peek().cloned() else {
                return Err(format!(
                    "at character {}: a statistic follows the \".\" (max, min, mean, median, p5, p95, std, var, pixels, length, area, surfaceRh, frsi or atRisk)",
                    self.here()
                ));
            };
            self.at += 1;
            let q = Quantity::parse(&id).ok_or_else(|| {
                format!(
                    "at character {id_at}: {} is no statistic (max, min, mean, median, p5, p95, std, var, pixels, length, area, surfaceRh, frsi or atRisk are)",
                    cut(&id)
                )
            })?;
            Some(q)
        } else {
            None
        };
        match (r, stat) {
            (Ref::Measurement(index), stat) => Ok(Expr::Measurement { index, stat }),
            (_, Some(_)) => Err(format!("at character {at}: only a measurement has statistics")),
            (Ref::Formula(i), None) => Ok(Expr::Formula(i)),
            (Ref::Param(p), None) => Ok(Expr::Param(p)),
        }
    }
}
