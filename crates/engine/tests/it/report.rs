//! The report page (`docs/report.md`): its size on each paper, blocks drawn only where they are placed, the thermal
//! block's pixels as the picture's, the layout and notes checked, saved with the analysis and in templates.

use planck_engine::Session;
use planck_engine::report::{Layout, Orientation, Paper};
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
    assert!(s.run("report.paper", &json!({ "paper": "a3" })).unwrap_err().contains("a4 or letter"));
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
        (json!({ "paper": "a3", "blocks": [] }), "a4 or letter"),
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
    assert!(s.run("export.report", &json!({ "path": dir.join("page.tif") })).unwrap_err().contains(".png, .jpg or .jpeg"));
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
