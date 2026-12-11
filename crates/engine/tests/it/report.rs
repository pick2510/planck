//! The report page (`docs/report.md`): its size on each paper, blocks drawn only where they are placed, the thermal
//! block's pixels as the picture's, the layout and notes checked, saved with the analysis and in templates.

use planck_engine::Session;
use planck_engine::report::{Kind, Layout, Orientation, Paper};
use planck_thermogram::palette::RenderFormat;
use serde_json::{Value, json};

use super::{Cleanup, flir, opened, temp_dir, tiff};

/// The page as an image.
fn page(s: &mut Session) -> image::RgbaImage {
    let (w, h, rgba) = s.report_rgba().unwrap();
    image::RgbaImage::from_raw(u32::try_from(w).unwrap(), u32::try_from(h).unwrap(), rgba).unwrap()
}

/// The page's pixel at `(x, y)` millimetres.
fn at(img: &image::RgbaImage, x: f32, y: f32) -> [u8; 4] {
    let k = 300.0 / 25.4;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    img.get_pixel((x * k) as u32, (y * k) as u32).0
}

const WHITE: [u8; 4] = [255, 255, 255, 255];

#[test]
fn the_page_is_a4_or_letter_at_300_dpi_either_way_up() {
    let mut s = opened(&flir());
    let size = |s: &mut Session| {
        let (w, h, _) = s.report_rgba().unwrap();
        (w, h)
    };
    assert_eq!(size(&mut s), (2480, 3508), "A4 upright by default");
    for (paper, orientation, want) in [("letter", "portrait", (2550, 3300)), ("a4", "landscape", (3508, 2480)), ("letter", "landscape", (3300, 2550))]
    {
        s.run("report.paper", &json!({ "paper": paper, "orientation": orientation })).unwrap();
        assert_eq!(size(&mut s), want, "{paper} {orientation}");
        // Every block of the built-in layout is on the page.
        let l = s.report_layout().unwrap();
        let (pw, ph) = l.size_mm();
        assert!(l.blocks.iter().all(|b| b.at[0] + b.at[2] <= pw + 0.05 && b.at[1] + b.at[3] <= ph + 0.05), "{l:?}");
    }
    // The bytes as PNG and JPEG.
    for format in [RenderFormat::Png, RenderFormat::Jpeg] {
        let bytes = s.report_bytes(format).unwrap();
        let img = image::load_from_memory(&bytes).unwrap();
        assert_eq!((img.width(), img.height()), (3300, 2550));
    }
    assert!(s.run("report.paper", &json!({ "paper": "a3" })).unwrap_err().contains("a4, letter or custom"));
}

#[test]
fn a_thermal_block_shows_the_pictures_own_pixels_and_draws_nowhere_else() {
    let dir = temp_dir("report-thermal");
    let _cleanup = Cleanup(dir.clone());
    let file = dir.join("a.tiff");
    // 20 × 10, warming to the right: fitted into 100 × 50 mm, each pixel a 5 mm square.
    tiff(&file, 20, 10, 20.0);
    let mut s = opened(&file);
    s.run("view.palette", &json!({ "palette": "turbo" })).unwrap();
    s.run("measure.add", &json!({ "items": [{ "shape": [2, 2, 4, 4], "name": "Box" }] })).unwrap();
    let layout = json!({ "blocks": [{ "kind": "thermal", "at": [20, 20, 100, 50], "labels": false }] });
    s.run("report.set", &json!({ "layout": layout })).unwrap();
    let img = page(&mut s);
    let picture = image::load_from_memory(&s.render_bytes(RenderFormat::Png).unwrap()).unwrap().to_rgba8();
    assert_eq!((picture.width(), picture.height()), (20, 10));
    // Each thermal pixel's middle is the picture's colour there (no smoothing).
    for (x, y) in [(0, 0), (19, 9), (10, 5), (15, 1)] {
        #[allow(clippy::cast_precision_loss)]
        let (mx, my) = (20.0 + 5.0 * x as f32 + 2.5, 20.0 + 5.0 * y as f32 + 2.5);
        assert_eq!(at(&img, mx, my), picture.get_pixel(x, y).0, "pixel ({x}, {y})");
    }
    // The box's left edge (thermal x = 2, 30 mm) is outlined, not the picture's colour.
    assert_ne!(at(&img, 30.0, 40.0), picture.get_pixel(2, 4).0);
    // Outside the block, the page is white.
    for (x, y) in [(10.0, 10.0), (125.0, 45.0), (60.0, 75.0), (60.0, 200.0)] {
        assert_eq!(at(&img, x, y), WHITE, "({x}, {y}) mm");
    }
}

#[test]
fn every_kind_draws_inside_its_block_only() {
    let mut s = opened(&flir());
    s.run("measure.add", &json!({ "items": [{ "shape": [[5, 55], [75, 55]], "name": "Edge" }, { "shape": [10, 10, 20, 15], "name": "Box" }] }))
        .unwrap();
    s.run("notes.set", &json!({ "text": "A note" })).unwrap();
    for kind in [
        "title",
        "thermal",
        "photo",
        "overlay",
        "colourBar",
        "measurements",
        "differences",
        "formulas",
        "profile",
        "histogram",
        "parameters",
        "provenance",
        "notes",
        "text",
    ] {
        let mut block = json!({ "kind": kind, "at": [60, 100, 90, 60] });
        if kind == "text" {
            block["text"] = json!("Free text");
        }
        s.run("report.set", &json!({ "layout": { "blocks": [block] } })).unwrap();
        let img = page(&mut s);
        let k = 300.0 / 25.4;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let (x0, y0, x1, y1) = ((60.0 * k) as u32, (100.0 * k) as u32, (150.0 * k) as u32 + 1, (160.0 * k) as u32 + 1);
        let mut inside = 0;
        for (x, y, p) in img.enumerate_pixels() {
            let within = x + 1 >= x0 && x <= x1 && y + 1 >= y0 && y <= y1;
            if p.0 != WHITE {
                assert!(within, "{kind}: drawn at ({x}, {y}) px, outside its block");
                inside += 1;
            }
        }
        assert!(inside > 100, "{kind}: drew nothing");
    }
}

#[test]
fn layouts_are_checked_with_reasons() {
    let mut s = opened(&flir());
    let set = |s: &mut Session, layout: Value| s.run("report.set", &json!({ "layout": layout }));
    for (layout, why) in [
        (json!({ "blocks": [{ "kind": "thermal", "at": [150, 10, 100, 50] }] }), "not on the page"),
        (json!({ "blocks": [{ "kind": "thermal", "at": [10, 10, 0, 50] }] }), "more than 0 mm"),
        (json!({ "blocks": [{ "kind": "thermal", "at": [10, 10, 50] }] }), "[x, y, width, height]"),
        (json!({ "blocks": [{ "kind": "chart", "at": [10, 10, 50, 50] }] }), "is no kind"),
        (json!({ "blocks": [{ "kind": "photo", "at": [10, 10, 50, 50], "labels": false }] }), "takes nothing else"),
        (json!({ "blocks": [{ "kind": "text", "at": [10, 10, 50, 50] }] }), "its text is required"),
        (json!({ "paper": "a3", "blocks": [] }), "a4, letter or {width, height}"),
        (json!({ "blocks": [], "zoom": 2 }), "is not one of"),
        (json!({ "blocks": [{ "kind": "histogram", "at": [10, 10, 50, 50], "measurement": -1 }] }), "its place"),
    ] {
        let e = set(&mut s, layout.clone()).unwrap_err();
        assert!(e.contains(why), "{layout}: {e}");
    }
    let many: Vec<Value> = (0..101).map(|_| json!({ "kind": "notes", "at": [10, 10, 10, 10] })).collect();
    assert!(set(&mut s, json!({ "blocks": many })).unwrap_err().contains("at most 100"));
    // Landscape A4 is 297 mm wide: a block there is on the page.
    set(&mut s, json!({ "orientation": "landscape", "blocks": [{ "kind": "thermal", "at": [150, 10, 140, 50] }] })).unwrap();
    // Notes are bounded too.
    assert!(s.run("notes.set", &json!({ "text": "x".repeat(10_001) })).unwrap_err().contains("at most"));
}

#[test]
fn notes_and_the_layout_are_saved_with_the_analysis_and_in_templates() {
    let dir = temp_dir("report-saved");
    let _cleanup = Cleanup(dir.clone());
    let file = dir.join("a.jpg");
    std::fs::copy(flir(), &file).unwrap();
    let mut s = opened(&file);
    assert_eq!(s.report_layout().unwrap(), Layout::default_for(Paper::A4, Orientation::Portrait));
    assert!(!s.analysis_json().unwrap().as_object().unwrap().contains_key("report"), "the built-in layout is not written");
    s.run("notes.set", &json!({ "text": "Line one\nLine two" })).unwrap();
    s.run("report.paper", &json!({ "paper": "letter" })).unwrap();
    assert!(s.unsaved());
    s.run("analysis.save", &Value::Null).unwrap();
    let again = opened(&file);
    assert_eq!(again.notes(), Some("Line one\nLine two"));
    assert_eq!(again.report_layout().unwrap().paper, Paper::Letter);
    // As a template, and back onto another file's page.
    let template = dir.join("mine.planck-report.json");
    s.run("report.saveTemplate", &json!({ "path": template })).unwrap();
    let mut other = opened(&flir());
    other.run("report.loadTemplate", &json!({ "path": template })).unwrap();
    assert_eq!(other.report_layout(), s.report_layout());
    // Saved again over itself, but never under another name or over another file.
    s.run("report.saveTemplate", &json!({ "path": template })).unwrap();
    assert!(s.run("report.saveTemplate", &json!({ "path": dir.join("mine.json") })).unwrap_err().contains(".planck-report.json"));
    let foreign = dir.join("other.planck-report.json");
    std::fs::write(&foreign, "{\"not\": \"a template\"}").unwrap();
    assert!(s.run("report.saveTemplate", &json!({ "path": foreign })).unwrap_err().contains("not a planck report template"));
    assert!(other.run("report.loadTemplate", &json!({ "path": foreign })).unwrap_err().contains("not a report template"));
    // Never the open thermogram's or its analysis's name, for the page either.
    assert!(s.run("export.report", &json!({ "path": file })).is_err());
    let out = dir.join("page.png");
    s.run("export.report", &json!({ "path": out })).unwrap();
    assert_eq!(image::image_dimensions(&out).unwrap(), (2550, 3300));
    assert!(s.run("export.report", &json!({ "path": dir.join("page.tif") })).unwrap_err().contains(".png, .jpg, .jpeg or .pdf"));
    let out = dir.join("page.pdf");
    s.run("export.report", &json!({ "path": out })).unwrap();
    assert!(std::fs::read(&out).unwrap().starts_with(b"%PDF-"));
    // A layout refused leaves the analysis as it was; the file's own back.
    let mut v = s.analysis_json().unwrap();
    v["report"] = json!({ "blocks": [{ "kind": "nothing", "at": [0, 0, 1, 1] }] });
    assert!(s.apply_analysis(&v.to_string()).unwrap_err().contains("report"));
    assert_eq!(s.report_layout().unwrap().paper, Paper::Letter);
    s.run("analysis.revert", &Value::Null).unwrap();
    assert_eq!(s.notes(), Some(""));
    assert_eq!(s.report_layout().unwrap(), Layout::default_for(Paper::A4, Orientation::Portrait));
}

#[test]
fn a_layout_moves_to_other_paper_scaled() {
    let l = Layout::default_for(Paper::A4, Orientation::Portrait);
    let on = l.on(Paper::A4, Orientation::Landscape);
    assert_eq!(on.blocks.len(), l.blocks.len());
    let (w, h) = on.size_mm();
    assert!(on.blocks.iter().all(|b| b.at[0] >= 0.0 && b.at[0] + b.at[2] <= w + 0.05 && b.at[1] + b.at[3] <= h + 0.05));
    // Back again, within rounding.
    let back = on.on(Paper::A4, Orientation::Portrait);
    for (a, b) in l.blocks.iter().zip(&back.blocks) {
        for (x, y) in a.at.iter().zip(&b.at) {
            assert!((x - y).abs() < 0.2, "{a:?} {b:?}");
        }
    }
    // Saved and read back, the same.
    assert_eq!(Layout::from_json(&l.to_json()).unwrap(), l);
}

#[test]
fn paper_changes_keep_the_analysis_saveable_and_the_built_in_layout_built_in() {
    let dir = temp_dir("report-paper");
    let _cleanup = Cleanup(dir.clone());
    let file = dir.join("a.jpg");
    std::fs::copy(flir(), &file).unwrap();
    let mut s = opened(&file);
    // The built-in layout follows the paper, laid out for it (landscape in two columns), and A4 upright again is
    // nothing to write.
    s.run("report.paper", &json!({ "paper": "letter" })).unwrap();
    s.run("report.paper", &json!({ "paper": "a4", "orientation": "landscape" })).unwrap();
    assert_eq!(s.report_layout().unwrap(), Layout::default_for(Paper::A4, Orientation::Landscape));
    // The orientation stays as it is unless given.
    s.run("report.paper", &json!({ "paper": "letter" })).unwrap();
    assert_eq!(s.report_layout().unwrap(), Layout::default_for(Paper::Letter, Orientation::Landscape));
    s.run("report.paper", &json!({ "paper": "a4", "orientation": "portrait" })).unwrap();
    assert!(!s.analysis_json().unwrap().as_object().unwrap().contains_key("report"));
    // Blocks laid out by hand, thin or at the page's edge, are scaled onto the page with a size, and still save.
    let blocks = json!([
        { "kind": "text", "at": [0, 0, 0.04, 10], "text": "x" },
        { "kind": "notes", "at": [209.9, 296.9, 0.1, 0.1] },
        { "kind": "thermal", "at": [10, 10, 100, 0.07] }
    ]);
    s.run("report.set", &json!({ "layout": { "blocks": blocks } })).unwrap();
    for (paper, orientation) in [("letter", "portrait"), ("a4", "landscape"), ("letter", "landscape"), ("a4", "portrait")] {
        s.run("report.paper", &json!({ "paper": paper, "orientation": orientation })).unwrap();
        s.run("analysis.save", &Value::Null).unwrap_or_else(|e| panic!("{paper} {orientation}: {e}"));
        assert_eq!(s.report_layout().unwrap().blocks.len(), 3);
    }
}

#[test]
fn long_text_in_narrow_blocks_draws_quickly() {
    let mut s = opened(&flir());
    s.run("notes.set", &json!({ "text": "x".repeat(10_000) })).unwrap();
    // A word of 10,000 characters in 100 blocks a millimetre wide: each wrapped in one pass.
    let blocks: Vec<Value> = (0..100).map(|i| json!({ "kind": "notes", "at": [1 + i * 2, 10, 1, 250] })).collect();
    s.run("report.set", &json!({ "layout": { "blocks": blocks } })).unwrap();
    let start = std::time::Instant::now();
    s.report_rgba().unwrap();
    assert!(start.elapsed() < std::time::Duration::from_secs(20), "{:?}", start.elapsed());
    // The blocks' texts are bounded together.
    let blocks: Vec<Value> = (0..2).map(|_| json!({ "kind": "text", "at": [10, 10, 50, 50], "text": "x".repeat(6000) })).collect();
    let e = s.run("report.set", &json!({ "layout": { "blocks": blocks } })).unwrap_err();
    assert!(e.contains("together"), "{e}");
    let named = json!([{ "kind": "histogram", "at": [10, 10, 50, 50], "measurement": "m".repeat(65) }]);
    assert!(s.run("report.set", &json!({ "layout": { "blocks": named } })).unwrap_err().contains("at most 64"));
}

#[test]
fn provenance_names_the_file_as_read_and_where_its_analysis_is() {
    use sha2::Digest;
    let dir = temp_dir("report-provenance");
    let _cleanup = Cleanup(dir.clone());
    let file = dir.join("a.jpg");
    std::fs::copy(flir(), &file).unwrap();
    let want: String = sha2::Sha256::digest(std::fs::read(&file).unwrap()).iter().map(|b| format!("{b:02x}")).collect();
    let mut s = opened(&file);
    assert_eq!(s.doc().unwrap().t.source_sha256(), Some(want.clone()));
    // Changed on disk after opening: the hash is still the one of what was read.
    std::fs::write(&file, b"changed").unwrap();
    assert_eq!(s.doc().unwrap().t.source_sha256(), Some(want));
    std::fs::copy(flir(), &file).unwrap();
    // Opened from bytes (a browser), the same.
    let mut b = Session::default();
    b.open_files(vec![("a.jpg".to_owned(), std::fs::read(flir()).unwrap())]).unwrap();
    assert_eq!(b.doc().unwrap().t.source_sha256(), s.doc().unwrap().t.source_sha256());
    // The page of a fresh file, then of one with changes, then saved: they differ only where the analysis's state
    // is told (the provenance block), so each state draws something of its own.
    let layout = json!({ "blocks": [{ "kind": "provenance", "at": [10, 10, 190, 60] }] });
    s.run("report.set", &json!({ "layout": layout })).unwrap();
    let unsaved = page(&mut s);
    s.run("analysis.save", &Value::Null).unwrap();
    let saved = page(&mut s);
    assert_ne!(unsaved, saved, "saving shows on the page");
}

#[test]
fn templates_are_never_written_over_the_thermogram_or_read_from_what_is_not_one() {
    let dir = temp_dir("report-template-safety");
    let _cleanup = Cleanup(dir.clone());
    let file = dir.join("a.jpg");
    std::fs::copy(flir(), &file).unwrap();
    let mut s = opened(&file);
    let before = std::fs::read(&file).unwrap();
    // A link or a second name for the thermogram, named as a template.
    #[cfg(unix)]
    {
        let link = dir.join("link.planck-report.json");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(s.run("report.saveTemplate", &json!({ "path": link })).is_err());
    }
    let hard = dir.join("hard.planck-report.json");
    if std::fs::hard_link(&file, &hard).is_ok() {
        assert!(s.run("report.saveTemplate", &json!({ "path": hard })).is_err());
    }
    assert_eq!(std::fs::read(&file).unwrap(), before, "the thermogram is untouched");
    // Not a template: a folder, a file too large, a thermogram.
    let folder = dir.join("folder.planck-report.json");
    std::fs::create_dir(&folder).unwrap();
    assert!(s.run("report.loadTemplate", &json!({ "path": folder })).is_err());
    let large = dir.join("large.planck-report.json");
    std::fs::write(&large, vec![b' '; (1 << 20) + 1]).unwrap();
    assert!(s.run("report.loadTemplate", &json!({ "path": large })).is_err());
    assert!(s.run("report.loadTemplate", &json!({ "path": file })).is_err());
    #[cfg(unix)]
    {
        let fifo = dir.join("fifo.planck-report.json");
        if std::process::Command::new("mkfifo").arg(&fifo).status().is_ok_and(|s| s.success()) {
            assert!(s.run("report.loadTemplate", &json!({ "path": fifo })).is_err());
        }
    }
}

#[test]
fn a_reversed_range_keeps_the_hottest_at_the_top_of_a_vertical_bar() {
    let mut s = opened(&flir());
    s.run("report.set", &json!({ "layout": { "blocks": [{ "kind": "colourBar", "at": [20, 20, 20, 150] }] } })).unwrap();
    let ends = |s: &mut Session| {
        let img = page(s);
        // The bar's middle, near its top and its bottom.
        (at(&img, 22.0, 23.0), at(&img, 22.0, 167.0))
    };
    s.run("range.set", &json!({ "low": 20, "high": 40 })).unwrap();
    let (top, bottom) = ends(&mut s);
    assert_ne!(top, bottom);
    // High to low: 40 °C is still at the top, in the colour the reversed palette gives it (the low end's).
    s.run("range.set", &json!({ "low": 40, "high": 20 })).unwrap();
    let (rtop, rbottom) = ends(&mut s);
    // Within a step of the bar's 512 colours (the two ends are sampled a little unevenly).
    let near = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 3);
    assert!(near(rtop, bottom) && near(rbottom, top), "{rtop:?} {rbottom:?} against {top:?} {bottom:?}");
    // Across, the coldest stays on the left either way round.
    s.run("report.set", &json!({ "layout": { "blocks": [{ "kind": "colourBar", "at": [20, 20, 150, 12] }] } })).unwrap();
    let across = |s: &mut Session| {
        let img = page(s);
        (at(&img, 21.5, 22.0), at(&img, 168.5, 22.0))
    };
    s.run("range.set", &json!({ "low": 20, "high": 40 })).unwrap();
    let (left, right) = across(&mut s);
    s.run("range.set", &json!({ "low": 40, "high": 20 })).unwrap();
    let (rleft, rright) = across(&mut s);
    assert!(near(rleft, right) && near(rright, left), "{rleft:?} {rright:?} against {left:?} {right:?}");
}

#[test]
fn a_template_is_saved_only_over_one_marked_as_version_1() {
    let dir = temp_dir("report-template-mark");
    let _cleanup = Cleanup(dir.clone());
    let s = opened(&flir());
    for mark in ["false", "2", "\"1\""] {
        let path = dir.join(format!("other{}.planck-report.json", mark.len()));
        let text = format!("{{\"planckReport\": {mark}}}");
        std::fs::write(&path, &text).unwrap();
        assert!(s.save_report_template(&path).is_err(), "{mark}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    }
    // A damaged version-1 template is written over (to repair it), whole.
    let damaged = dir.join("damaged.planck-report.json");
    std::fs::write(&damaged, "{\"planckReport\": 1, \"blocks\": 7}").unwrap();
    s.save_report_template(&damaged).unwrap();
    let mut other = opened(&flir());
    other.load_report_template(&damaged).unwrap();
    // No temporary file is left beside it.
    let left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("planck-tmp")).collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn provenance_follows_where_the_analysis_came_from() {
    let dir = temp_dir("report-from");
    let _cleanup = Cleanup(dir.clone());
    let file = dir.join("a.jpg");
    std::fs::copy(flir(), &file).unwrap();
    let mut s = opened(&file);
    s.run("measure.add", &json!({ "items": [{ "shape": [2, 2, 4, 4], "name": "Box" }] })).unwrap();
    let elsewhere = dir.join("other.planck.json");
    s.run("analysis.save", &json!({ "path": elsewhere })).unwrap();
    assert_eq!(s.doc().unwrap().analysis_from.as_deref(), Some("other.planck.json"));
    // Applied to the file afresh: named as where it came from, not as "none".
    let mut t = opened(&file);
    t.apply_analysis_file(&elsewhere).unwrap();
    assert_eq!(t.doc().unwrap().analysis_from.as_deref(), Some("other.planck.json"));
    // Saved beside the file, or back to the file's own: no other file to name.
    t.run("analysis.save", &Value::Null).unwrap();
    assert_eq!(t.doc().unwrap().analysis_from, None);
    // Opened again with that sidecar beside it: beside the file, nothing else named.
    assert_eq!(opened(&file).doc().unwrap().analysis_from, None);
    // Saved into a project: the project is what holds it; closed, the project is named.
    t.apply_analysis_file(&elsewhere).unwrap();
    let project = dir.join("p.planck-project.json");
    t.run("project.new", &json!({ "path": project, "files": [file] })).unwrap();
    assert_eq!(t.doc().unwrap().analysis_from, None);
    t.run("project.close", &Value::Null).unwrap();
    assert_eq!(t.doc().unwrap().analysis_from.as_deref(), Some("p.planck-project.json"));
    // An analysis applied while a project is open keeps its own name when the project closes.
    t.run("project.open", &json!({ "path": project })).unwrap();
    t.apply_analysis_file(&elsewhere).unwrap();
    t.run("project.close", &Value::Null).unwrap();
    assert_eq!(t.doc().unwrap().analysis_from.as_deref(), Some("other.planck.json"));
    s.run("analysis.revert", &Value::Null).unwrap();
    assert_eq!(s.doc().unwrap().analysis_from, None);
}

#[test]
fn blocks_name_measurements_as_commands_do_and_layouts_are_checked_however_set() {
    let mut s = opened(&flir());
    s.run("measure.add", &json!({ "items": [{ "shape": [2, 2, 4, 4], "name": "Étage" }, { "shape": [8, 8, 4, 4], "name": "Twin" }] })).unwrap();
    // Unicode case ignored, as in commands.
    assert_eq!(s.find_measurement("étage"), Ok(0));
    // A layout built in code is checked as one given as JSON.
    let mut l = Layout::default_for(Paper::A4, Orientation::Portrait);
    l.blocks[0].at = [500.0, 0.0, 10.0, 10.0];
    assert!(s.set_report(Some(l)).unwrap_err().contains("not on the page"));
}

#[test]
fn a_preview_is_drawn_small_with_its_lines_still_drawn() {
    let mut t = opened(&flir());
    t.run("measure.add", &json!({ "items": [{ "shape": "2,2;30,20" }] })).unwrap();
    for k in [0.5, 1.3, 2.7] {
        let (w, h, rgba) = t.report_preview(k).unwrap();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let want = ((210.0_f32 * k).round() as usize, (297.0_f32 * k).round() as usize);
        assert_eq!((w, h), want);
        assert_eq!(rgba.len(), w * h * 4);
    }
}

#[test]
fn a_default_layout_is_used_by_files_without_one_and_never_takes_a_files_own() {
    let mut s = opened(&flir());
    let builtin = Layout::default_for(Paper::A4, Orientation::Portrait);
    let mine = json!({ "paper": "letter", "orientation": "landscape", "blocks": [{ "kind": "thermal", "at": [10, 10, 100, 80] }] });
    s.run("report.set", &json!({ "layout": mine })).unwrap();
    let own = s.report_layout().unwrap();
    s.run("report.setDefault", &Value::Null).unwrap();
    assert!(s.has_default_report());
    assert_eq!(s.default_report(), own);
    // The file keeps its own layout (its analysis draws the same page anywhere).
    assert_eq!(s.doc().unwrap().report.as_ref(), Some(&own));
    // Reset: the file follows the default now; the built-in layout set by hand is written (another planck has
    // another default).
    s.run("report.set", &json!({ "layout": null })).unwrap();
    assert_eq!((s.doc().unwrap().report.as_ref(), s.report_layout().unwrap()), (None, own.clone()));
    s.set_report(Some(builtin.clone())).unwrap();
    assert_eq!(s.doc().unwrap().report.as_ref(), Some(&builtin));
    // Paper changed on the default: its blocks scaled, kept with the file.
    s.run("report.set", &json!({ "layout": null })).unwrap();
    s.run("report.paper", &json!({ "paper": "a4" })).unwrap();
    let scaled = s.report_layout().unwrap();
    assert_eq!((scaled.paper, scaled.orientation, scaled.blocks.len()), (Paper::A4, Orientation::Landscape, 1));
    assert_eq!(s.doc().unwrap().report.as_ref(), Some(&scaled));
    // Another file without a layout of its own gets the default.
    s.open(&flir(), true).unwrap();
    assert_eq!(s.report_layout().unwrap(), own);
    // Back to the built-in one, and the built-in layout of A4 upright not written again.
    s.run("report.setDefault", &json!({ "on": false })).unwrap();
    assert!(!s.has_default_report());
    assert_eq!(s.report_layout().unwrap(), builtin);
    s.set_report(Some(builtin.clone())).unwrap();
    assert_eq!(s.doc().unwrap().report, None);
    // A default too large for the viewer's settings is refused, and the one before kept.
    // (10,000 characters of text at most, but three bytes each in JSON, and 100 blocks.)
    let text = "€".repeat(2500);
    let mut big: Vec<Value> = (0..4).map(|i| json!({ "kind": "text", "at": [10, 10 + i * 20, 50, 10], "text": text })).collect();
    big.extend((0..90).map(|i| json!({ "kind": "photo", "at": [100 + (i % 9) * 10, 10 + (i / 9) * 25, 9.5, 24.5] })));
    s.run("report.set", &json!({ "layout": { "blocks": big } })).unwrap();
    let e = s.run("report.setDefault", &Value::Null).unwrap_err();
    assert!(e.contains("too large"), "{e}");
    assert!(!s.has_default_report());
}

#[test]
fn a_template_goes_out_and_comes_back_as_bytes() {
    let mut s = opened(&flir());
    s.run("report.paper", &json!({ "paper": "letter", "orientation": "landscape" })).unwrap();
    let laid = s.report_layout().unwrap();
    let (name, bytes) = s.report_template_download().unwrap();
    assert_eq!(name, "flir_c2.planck-report.json");
    s.run("report.set", &json!({ "layout": null })).unwrap();
    s.load_report_template_bytes(&name, &bytes).unwrap();
    assert_eq!(s.report_layout().unwrap(), laid);
    // Not a template: refused, the layout kept.
    for bad in [&b"{}"[..], b"not json", br#"{"planckReport": 2, "blocks": []}"#] {
        assert!(s.load_report_template_bytes("x.json", bad).is_err());
        assert_eq!(s.report_layout().unwrap(), laid);
    }
}

#[test]
fn the_fingerprint_follows_what_the_page_shows() {
    let mut s = opened(&flir());
    let a = s.report_fingerprint();
    assert_eq!(s.report_fingerprint(), a, "nothing changed");
    let mut seen = vec![a];
    for (id, p) in [
        ("notes.set", json!({ "text": "Warm" })),
        ("measure.add", json!({ "items": [{ "shape": "10,10" }] })),
        ("params.set", json!({ "emissivity": 0.9 })),
        ("view.unit", json!({ "unit": "f" })),
        ("report.paper", json!({ "paper": "letter" })),
        ("report.setDefault", json!({})),
    ] {
        s.run(id, &p).unwrap();
        let now = s.report_fingerprint();
        assert!(!seen.contains(&now), "{id}");
        seen.push(now);
    }
    // Saved: the provenance no longer says "with changes not saved", though nothing else changed.
    let dir = temp_dir("report-fingerprint");
    let _cleanup = Cleanup(dir.clone());
    let saved = dir.join("t.planck.json");
    s.save_analysis(Some(&saved), false).unwrap();
    s.run("notes.set", &json!({ "text": "Warmer" })).unwrap();
    let unsaved = s.report_fingerprint();
    s.save_analysis(Some(&saved), true).unwrap();
    assert_ne!(s.report_fingerprint(), unsaved);
    // Asked again with nothing changed: the same (no redraw every frame).
    assert_eq!(s.report_fingerprint(), s.report_fingerprint());
}

#[test]
fn a_page_takes_any_paper_any_dpi_and_fits_its_blocks() {
    let mut s = opened(&flir());
    // Custom paper, kept as {width, height}; either way up.
    s.run("report.paper", &json!({ "paper": "custom", "width": 100, "height": 60, "orientation": "portrait" })).unwrap();
    let l = s.report_layout().unwrap();
    assert_eq!((l.paper, l.size_mm()), (Paper::Custom { width: 100.0, height: 60.0 }, (100.0, 60.0)));
    assert_eq!(l.to_json()["paper"], json!({ "width": 100.0, "height": 60.0 }));
    assert_eq!(Layout::from_json(&l.to_json()).unwrap(), l);
    let (w, h, _) = s.report_rgba().unwrap();
    assert_eq!((w, h), (1181, 709), "100 × 60 mm at 300 dpi");
    for bad in [
        json!({ "paper": "custom", "width": 5, "height": 60 }),
        json!({ "paper": "custom", "width": 100 }),
        json!({ "paper": "a4", "width": 100, "height": 60 }),
        json!({ "paper": "a3" }),
    ] {
        assert!(s.run("report.paper", &bad).is_err(), "{bad}");
    }
    // The dpi: kept with the layout, the saved page that many pixels; too many pixels refused.
    s.run("report.paper", &json!({ "paper": "a4", "orientation": "portrait" })).unwrap();
    s.run("report.dpi", &json!({ "dpi": 150 })).unwrap();
    assert_eq!(s.report_layout().unwrap().to_json()["dpi"], json!(150));
    let (w, h, _) = s.report_rgba().unwrap();
    assert_eq!((w, h), (1240, 1754));
    for bad in [json!({ "dpi": 50 }), json!({ "dpi": 601 }), json!({ "dpi": 200.5 })] {
        assert!(s.run("report.dpi", &bad).is_err(), "{bad}");
    }
    s.run("report.paper", &json!({ "paper": "custom", "width": 1000, "height": 1000 })).unwrap();
    let e = s.run("report.dpi", &json!({ "dpi": 600 })).unwrap_err();
    assert!(e.contains("million"), "{e}");
    // Fitted: only the thermal image and the colour bar, on a page of just them and the margin.
    let only = json!({ "blocks": [
        { "kind": "thermal", "at": [40, 50, 80, 60] },
        { "kind": "colourBar", "at": [40, 112, 80, 12] },
    ] });
    s.run("report.set", &json!({ "layout": only })).unwrap();
    s.run("report.fitPage", &json!({ "margin": 2 })).unwrap();
    let l = s.report_layout().unwrap();
    assert_eq!(l.size_mm(), (84.0, 78.0));
    assert_eq!(l.blocks.iter().map(|b| b.at).collect::<Vec<_>>(), [[2.0, 2.0, 80.0, 60.0], [2.0, 64.0, 80.0, 12.0]]);
    let img = page(&mut s);
    assert_eq!((img.width(), img.height()), (992, 921));
    assert_ne!(at(&img, 40.0, 30.0), WHITE, "the thermal image fills the page");
    // The built-in layout with another dpi and text size is still the built-in one for other paper, keeping them.
    s.run("report.set", &json!({ "layout": null })).unwrap();
    s.run("report.dpi", &json!({ "dpi": 150 })).unwrap();
    s.run("report.textScale", &json!({ "scale": 1.2 })).unwrap();
    s.run("report.paper", &json!({ "paper": "letter", "orientation": "landscape" })).unwrap();
    let l = s.report_layout().unwrap();
    assert_eq!(l.blocks, Layout::default_for(Paper::Letter, Orientation::Landscape).blocks);
    assert_eq!((l.dpi, l.text_scale), (150, 1.2));
    // Fitted near the largest paper: the margin given up rather than the page refused.
    let wide = json!({ "paper": { "width": 1000, "height": 300 }, "dpi": 72, "blocks": [{ "kind": "thermal", "at": [2, 10, 996, 100] }] });
    s.run("report.set", &json!({ "layout": wide })).unwrap();
    s.run("report.fitPage", &json!({ "margin": 5 })).unwrap();
    let l = s.report_layout().unwrap();
    assert!((l.size_mm().0 - 1000.0).abs() < 0.01, "{:?}", l.size_mm());
    assert!(s.run("report.set", &json!({ "layout": { "blocks": [] } })).is_ok());
    assert!(s.run("report.fitPage", &json!({})).unwrap_err().contains("no blocks"));
}

#[test]
fn text_is_drawn_larger_or_smaller_for_the_page_or_a_block() {
    let mut s = opened(&flir());
    let text = json!({ "blocks": [{ "kind": "text", "at": [10, 10, 150, 20], "text": "Seen from the hall" }] });
    s.run("report.set", &json!({ "layout": text })).unwrap();
    // How far right the text's ink reaches, millimetres.
    let reach = |s: &mut Session| {
        let img = page(s);
        (0..1600).rev().map(|i| i as f32 / 10.0).find(|&x| (0..20).any(|j| at(&img, x, 10.0 + j as f32) != WHITE)).unwrap_or(0.0)
    };
    let one = reach(&mut s);
    s.run("report.textScale", &json!({ "scale": 2 })).unwrap();
    let page_two = reach(&mut s);
    assert!((page_two - 10.0) > (one - 10.0) * 1.8, "{one} → {page_two}");
    // The block's own multiplies the page's.
    s.run("report.textScale", &json!({ "scale": 0.5, "block": 0 })).unwrap();
    let both = reach(&mut s);
    assert!((both - one).abs() < 1.0, "{one} vs {both}");
    // Scaled, a block still draws only inside its own rectangle.
    let all: Vec<Value> = Kind::ALL
        .iter()
        .enumerate()
        .map(|(i, k)| {
            let (x, y) = (10 + (i % 3) * 65, 10 + (i / 3) * 55);
            let mut b = json!({ "kind": k.id(), "at": [x, y, 55, 45], "textScale": 3 });
            if *k == Kind::Text {
                b["text"] = json!("Seen from the hall, the door closed, the socket warm to the touch");
            }
            b
        })
        .collect();
    let mut t = opened(&flir());
    t.run("measure.add", &json!({ "items": [{ "shape": "40,30", "name": "Socket" }, { "shape": "5,5;70,50", "name": "Line" }] })).unwrap();
    t.run("report.set", &json!({ "layout": { "blocks": all } })).unwrap();
    let img = page(&mut t);
    for i in 0..Kind::ALL.len() {
        let (x, y) = (10.0 + (i % 3) as f32 * 65.0, 10.0 + (i / 3) as f32 * 55.0);
        // Just outside each block's right and bottom edges, in the gaps between: still white.
        for j in 0..20 {
            let f = j as f32 / 20.0;
            assert_eq!(at(&img, x + 55.6, y + f * 45.0), WHITE, "block {i} right");
            assert_eq!(at(&img, x + f * 55.0, y + 45.6), WHITE, "block {i} below");
        }
    }
    let l = s.report_layout().unwrap().to_json();
    assert_eq!((l["textScale"].as_f64(), l["blocks"][0]["textScale"].as_f64()), (Some(2.0), Some(0.5)));
    for bad in [json!({ "scale": 5 }), json!({ "scale": 0.1 }), json!({ "scale": 1, "block": 3 })] {
        assert!(s.run("report.textScale", &bad).is_err(), "{bad}");
    }
}

#[test]
fn an_overlay_shows_the_photo_around_the_thermal_image_with_its_measurements() {
    let mut s = opened(&flir());
    s.run("measure.add", &json!({ "items": [{ "shape": [10, 10, 20, 15], "name": "Box" }] })).unwrap();
    let block = json!({ "kind": "overlay", "at": [10, 10, 190, 150] });
    s.run("report.set", &json!({ "layout": { "blocks": [block.clone()] } })).unwrap();
    let with = page(&mut s);
    // The photo the whole block across, around the inset: its left side and bottom corners drawn on (the top is sky).
    let (px, py) = (s.doc().unwrap().t.visible.as_ref().unwrap().width(), s.doc().unwrap().t.visible.as_ref().unwrap().height());
    let h = 190.0 * py as f32 / px as f32;
    for (x, y) in [(12.0, 10.0 + h / 2.0), (12.0, 10.0 + h - 2.0), (198.0, 10.0 + h - 2.0)] {
        assert_ne!(at(&with, x, y), WHITE, "({x}, {y})");
    }
    // Labels off: the same picture but for the name's tag; the outline stays (as on the thermal block).
    let mut off = block.clone();
    off["labels"] = json!(false);
    s.run("report.set", &json!({ "layout": { "blocks": [off] } })).unwrap();
    assert_eq!(s.report_layout().unwrap().to_json()["blocks"][0]["labels"], json!(false));
    let without = page(&mut s);
    assert_ne!(with, without, "the name is drawn");
    // Without measurements: differs again, where the outline was.
    s.run("measure.remove", &json!({ "name": "Box" })).unwrap();
    assert_ne!(page(&mut s), without, "the outline is drawn");
    // A file with no photo: says so in the block.
    let dir = temp_dir("report-overlay");
    let _cleanup = Cleanup(dir.clone());
    let t = dir.join("t.tiff");
    tiff(&t, 8, 6, 20.0);
    let mut s = opened(&t);
    s.run("report.set", &json!({ "layout": { "blocks": [block] } })).unwrap();
    let img = page(&mut s);
    assert!((0..100).any(|i| at(&img, 12.0 + i as f32 * 0.5, 17.0) != WHITE), "a line saying why");
}

#[test]
fn the_thermal_and_overlay_blocks_show_edges_and_smooth_pixels_as_the_view_does() {
    let mut s = opened(&flir());
    s.run("measure.add", &json!({ "items": [{ "shape": [10, 10, 20, 15], "name": "Box" }] })).unwrap();
    let blocks = json!([{ "kind": "thermal", "at": [10, 10, 120, 90], "labels": false }, { "kind": "overlay", "at": [10, 110, 120, 90] }]);
    s.run("report.set", &json!({ "layout": { "blocks": blocks } })).unwrap();
    let plain = page(&mut s);
    // The box's outline (black under white) at its top-left corner: thermal pixel 10 of 80 across 120 mm.
    let corner = |img: &image::RgbaImage| at(img, 10.0 + 10.0 * 1.5, 10.0 + 10.0 * 1.5);
    let outlined = corner(&plain);
    assert!(outlined == WHITE || outlined == [0, 0, 0, 255], "on the outline: {outlined:?}");
    s.run("view.edges", &json!({ "percent": 80 })).unwrap();
    let edged = page(&mut s);
    assert_ne!(edged, plain, "edges drawn");
    // The picture is larger with edges; the outline is where it was.
    assert_eq!(corner(&edged), outlined);
    s.run("view.edges", &json!({ "percent": 0 })).unwrap();
    assert_eq!(page(&mut s), plain);
    s.run("view.smooth", &json!({ "on": true })).unwrap();
    let smooth = page(&mut s);
    assert_ne!(smooth, plain, "smoothed");
    assert_eq!(corner(&smooth), outlined);
}

#[test]
fn an_overlays_outlines_lie_where_the_alignment_puts_the_thermal_pixels() {
    let mut s = opened(&flir());
    s.run("align.auto", &json!({ "on": false })).unwrap();
    s.run("align.shift", &json!({ "x": 12, "y": -7 })).unwrap();
    s.run("measure.add", &json!({ "items": [{ "shape": [10, 10, 20, 15], "name": "Box" }] })).unwrap();
    // Where the viewer's Overlay puts thermal pixel (10, 10).
    s.run("view.mode", &json!({ "mode": "overlay" })).unwrap();
    s.update_picture().unwrap();
    let c = s.doc().unwrap().composite().unwrap();
    let (map, pw, ph) = (c.thermal.unwrap(), c.width as f32, c.height as f32);
    let (cx, cy) = map.to_picture(10.0, 10.0);
    s.run("view.mode", &json!({ "mode": "thermal" })).unwrap();
    s.run("report.set", &json!({ "layout": { "blocks": [{ "kind": "overlay", "at": [10, 10, 190, 150], "labels": false }] } })).unwrap();
    let img = page(&mut s);
    // The picture as wide as the block, in the middle of its height.
    let k = 190.0 / pw;
    let top = 10.0 + (150.0 - ph * k) / 2.0;
    let corner = at(&img, 10.0 + cx * k, top + cy * k);
    assert!(corner == WHITE || corner == [0, 0, 0, 255], "the box's corner on its outline: {corner:?}");
}

#[test]
fn a_saved_page_waits_for_the_automatic_alignment() {
    let mut s = opened(&flir());
    s.run("report.set", &json!({ "layout": { "blocks": [{ "kind": "overlay", "at": [10, 10, 190, 150] }] } })).unwrap();
    // Not shown in the view: the fit not run yet; saved, the page has it, as planck-cli's and MCP's do.
    assert!(matches!(s.fit_status(), planck_engine::FitStatus::NotNeeded | planck_engine::FitStatus::Running));
    let bytes = s.report_bytes(RenderFormat::Png).unwrap();
    assert!(!matches!(s.fit_status(), planck_engine::FitStatus::NotNeeded | planck_engine::FitStatus::Running), "{:?}", s.fit_status());
    assert_eq!(s.report_bytes(RenderFormat::Png).unwrap(), bytes, "the same page again");
    // Without an overlay (nor edges), nothing is waited for.
    let mut t = opened(&flir());
    t.report_bytes(RenderFormat::Png).unwrap();
    assert_eq!(t.fit_status(), planck_engine::FitStatus::NotNeeded);
}

#[test]
fn the_parameters_block_names_the_inside_climate_in_the_unit_shown() {
    use planck_engine::climate::report_text;
    use planck_thermogram::Unit;
    use planck_thermogram::humidity::Climate;
    let c = Climate::new(20.0, 50.0).unwrap();
    assert_eq!(report_text(&c, Unit::Celsius, None), "Inside climate: 20.0 °C, 50 % (given by hand), dew point 9.3 °C");
    assert_eq!(report_text(&c, Unit::Fahrenheit, None), "Inside climate: 68.0 °F, 50 % (given by hand), dew point 48.7 °F");
    assert_eq!(report_text(&c, Unit::Kelvin, None), "Inside climate: 293.1 K, 50 % (given by hand), dew point 282.4 K");
    let rh = |h: f64| report_text(&Climate::new(20.0, h).unwrap(), Unit::Celsius, None);
    assert!(rh(55.5).contains(" 55.5 % "));
    assert!(rh(100.0).contains(" 100 % "));
    // Never rounded to none nor to saturation.
    assert!(rh(0.04).contains(" below 0.1 % "), "{}", rh(0.04));
    assert!(rh(99.97).contains(" above 99.9 % "), "{}", rh(99.97));
    // A dew point below the formula's range, said in the unit shown.
    let dry = Climate::new(-30.0, 5.0).unwrap();
    assert!(report_text(&dry, Unit::Celsius, None).ends_with("dew point below -40.0 °C, outside the formula's range"));
    assert!(report_text(&dry, Unit::Kelvin, None).ends_with("dew point below 233.1 K, outside the formula's range"));
    // On the page: the Parameters block draws something more with a climate, and the same again without it.
    let mut s = opened(&flir());
    let layout = json!({ "blocks": [{ "kind": "parameters", "at": [10, 10, 190, 80] }] });
    s.run("report.set", &json!({ "layout": layout })).unwrap();
    let without = page(&mut s);
    let before = s.report_fingerprint();
    s.run("climate.set", &json!({ "air": 20.0, "humidity": 50.0 })).unwrap();
    // The viewer's preview redraws for it.
    assert_ne!(s.report_fingerprint(), before);
    let with = page(&mut s);
    assert_ne!(without, with, "the climate shows on the page");
    s.run("climate.clear", &Value::Null).unwrap();
    assert_eq!(page(&mut s), without);
}

/// The streams of a PDF, unpacked where they are zlib-packed: what a reader would see in them.
fn pdf_streams(pdf: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut rest = pdf;
    while let Some(i) = rest.windows(7).position(|w| w == b"stream\n") {
        let body = &rest[i + 7..];
        let end = body.windows(10).position(|w| w == b"\nendstream").unwrap();
        let raw = &body[..end];
        out.push(miniz_oxide::inflate::decompress_to_vec_zlib(raw).unwrap_or_else(|_| raw.to_vec()));
        rest = &body[end + 10..];
    }
    out
}

fn contains(hay: &[u8], needle: &str) -> bool {
    hay.windows(needle.len()).any(|w| w == needle.as_bytes())
}

#[test]
fn a_report_saved_as_pdf_keeps_text_as_text_and_pixels_as_measured() {
    let mut s = opened(&flir());
    // One thermal block 80 × 60 mm (the file's 80 × 60 pixels), a text block with a character only the
    // fallback font has, on a custom paper.
    let layout = json!({ "paper": { "width": 150, "height": 100 }, "blocks": [
        { "kind": "thermal", "at": [10, 10, 80, 60], "labels": false },
        { "kind": "text", "at": [95, 10, 50, 20], "text": "Wall → 21 °C" },
    ] });
    s.run("report.set", &json!({ "layout": layout })).unwrap();
    let pdf = s.report_pdf().unwrap();
    assert!(pdf.starts_with(b"%PDF-") && pdf.trim_ascii_end().ends_with(b"%%EOF"));
    // The same page, the same bytes: nothing in it depends on when it was made.
    assert_eq!(s.report_pdf().unwrap(), pdf);
    // The paper, in points (72 an inch).
    assert!(contains(&pdf, "/MediaBox [0 0 425.19"), "150 mm wide");
    assert!(contains(&pdf, "283.46"), "100 mm high");
    assert!(contains(&pdf, "/Producer (planck "));
    // Both fonts embedded as subsets, each with a map back to the characters (copyable, searchable).
    assert!(contains(&pdf, "+Ubuntu-Light") && contains(&pdf, "+Hack-Regular"), "the arrow from the fallback font");
    assert_eq!(pdf.windows(10).filter(|w| w == b"/FontFile2").count(), 2);
    let streams = pdf_streams(&pdf);
    let cmaps: Vec<&Vec<u8>> = streams.iter().filter(|s| contains(s, "begincmap")).collect();
    assert_eq!(cmaps.len(), 2);
    assert!(cmaps.iter().any(|c| contains(c, "<2192>")), "→ maps back to U+2192");
    assert!(cmaps.iter().any(|c| contains(c, "<0057>")), "W maps back to U+0057");
    // The text is drawn as text, not as outlines.
    let content = streams.iter().find(|s| contains(s, "BT")).expect("a content stream with text");
    assert!(contains(content, "Tf") && contains(content, "TJ"));
    // The thermal image embedded once, its pixels repeated to 300 dpi (80 mm: 12 times its 80 pixels), unsmoothed.
    assert!(contains(&pdf, "/Width 960") && contains(&pdf, "/Height 720"));
    assert!(contains(&pdf, "/Interpolate false"));
    // Opaque: no soft mask. With a part transparent, its alpha goes along.
    assert!(!contains(&pdf, "/SMask"));
    // Another palette, the same text: another file, its identifier too.
    let id = |pdf: &[u8]| {
        let at = pdf.windows(4).position(|w| w == b"/ID ").unwrap();
        pdf[at..at + 80].to_vec()
    };
    s.run("view.palette", &json!({ "palette": "inferno" })).unwrap();
    let other = s.report_pdf().unwrap();
    assert_ne!(id(&other), id(&pdf), "the pictures are part of the identifier");
    s.run("scale.transparent", &json!({ "below": 30.0 })).unwrap();
    assert!(contains(&s.report_pdf().unwrap(), "/SMask"));
    // A picture fine enough already (the overlay: the photo's 640 pixels over 88 mm, over 150 dpi) is embedded as
    // it is, not repeated; the colour bar only along its coarse side.
    let layout = json!({ "blocks": [
        { "kind": "overlay", "at": [10, 10, 88, 66] },
        { "kind": "colourBar", "at": [10, 80, 180, 12] },
    ] });
    s.run("report.set", &json!({ "layout": layout })).unwrap();
    let pdf = s.report_pdf().unwrap();
    assert!(contains(&pdf, "/Width 640") && contains(&pdf, "/Height 480"), "the photo-sized overlay as it is");
    // Every picture under the limit, whatever its block's size.
    let sizes = |pdf: &[u8]| -> Vec<u64> {
        let text = String::from_utf8_lossy(pdf);
        text.split("/Width ").skip(1).map(|t| t.split(|c: char| !c.is_ascii_digit()).next().unwrap().parse().unwrap()).collect()
    };
    assert!(sizes(&pdf).iter().all(|&w| w <= 16_000), "{:?}", sizes(&pdf));
}

#[test]
fn the_report_names_the_outside_air_and_what_the_cyan_marks() {
    use planck_engine::climate::report_risk_lines;
    use planck_thermogram::Unit;
    use planck_thermogram::building::{Building, Limits};
    use planck_thermogram::humidity::Climate;
    let climate = Climate::new(20.0, 50.0).unwrap();
    let inside = Building { climate, outside_c: None, limits: Limits::default() };
    assert!(report_risk_lines(&inside, false, Unit::Celsius, None).is_empty());
    assert_eq!(report_risk_lines(&inside, true, Unit::Celsius, None), ["Surfaces at risk, in cyan: at or below 12.6 °C (80 % surface humidity)"]);
    let b = Building { outside_c: Some(0.0), limits: Limits::new(80.0, Some(0.75)).unwrap(), ..inside };
    assert_eq!(
        report_risk_lines(&b, true, Unit::Fahrenheit, None),
        [
            "Outside air: 32.0 °F (given by hand), minimum fRsi 0.63",
            "Surfaces at risk, in cyan: at or below 59.0 °F (80 % surface humidity or fRsi 0.75)"
        ]
    );
}
