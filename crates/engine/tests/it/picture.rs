//! The picture: the image with each pixel inside a measurement with local parameters read with those (the last such
//! measurement in the list where several cover it). What is shown, the colour scale's range, the temperature under
//! the pointer, the image's statistics, the temperatures saved and the measurements without local parameters read it.

use std::path::{Path, PathBuf};

use planck_engine::{ReadBy, Session, TemperatureFormat};
use planck_thermogram::Thermogram;
use planck_thermogram::palette::RenderFormat;
use planck_thermogram::plain::CsvSeparator;
use serde_json::json;

use super::{fixture, opened, temp_dir};

/// A radiometric file made here, warming from 20 °C to 60 °C, with an atmosphere model.
fn file(dir: &Path, name: &str) -> PathBuf {
    let mut b = fixture::Builder::gradient(40, 30, 20.0, 60.0);
    b.realistic_atmosphere = true;
    let path = dir.join(name);
    std::fs::write(&path, b.jpeg()).unwrap();
    path
}

/// The image of `path` read with `emissivity` throughout.
fn whole(path: &Path, emissivity: f64) -> Thermogram {
    let mut s = opened(path);
    s.run("params.set", &json!({ "emissivity": emissivity })).unwrap();
    s.doc().unwrap().t.clone()
}

/// A box (x, y, width, height) and the emissivity it is read with.
type Local = ((usize, usize, usize, usize), f64);

/// The image of `path`, with the pixels of the boxes given taken from the image read with their emissivity, in order.
fn expected(path: &Path, boxes: &[Local]) -> Thermogram {
    let mut t = opened(path).doc().unwrap().t.clone();
    for &((x, y, w, h), e) in boxes {
        let with = whole(path, e);
        for yy in y..y + h {
            for xx in x..x + w {
                t.take_pixel(&with, xx, yy);
            }
        }
    }
    t
}

fn bits(t: &Thermogram) -> Vec<u32> {
    t.celsius().iter().map(|v| v.to_bits()).collect()
}

fn picture_bits(s: &Session) -> Vec<u32> {
    bits(&s.picture().unwrap())
}

#[test]
fn without_local_parameters_the_picture_is_the_image() {
    let dir = temp_dir("picture-plain");
    let path = file(&dir, "wall.jpg");
    let mut s = opened(&path);
    s.run("measure.add", &json!({ "items": [{ "shape": "5,5,10,8", "name": "A" }] })).unwrap();
    assert!(matches!(s.picture(), Some(ReadBy::Image(_))));
    let doc = s.doc().unwrap();
    assert_eq!(s.picture_stats(), doc.stats);
    assert_eq!(s.picture_extremes(), doc.extremes);
    assert_eq!(s.temperature_at(7, 7), doc.t.at(7, 7));
}

#[test]
fn each_pixel_is_read_with_the_local_parameters_of_the_measurement_covering_it() {
    let dir = temp_dir("picture-local");
    let path = file(&dir, "wall.jpg");
    let mut s = opened(&path);
    let image = s.doc().unwrap().t.clone();
    s.run("measure.add", &json!({ "items": [{ "shape": "5,5,10,8", "name": "A" }] })).unwrap();
    s.run("measure.setParameters", &json!({ "name": "A", "emissivity": 0.6 })).unwrap();
    let want = expected(&path, &[((5, 5, 10, 8), 0.6)]);
    assert_eq!(picture_bits(&s), bits(&want));
    assert_ne!(bits(&want), bits(&image), "the premise: other parameters, other temperatures");
    // Under the pointer, inside and outside.
    assert_eq!(s.temperature_at(7, 7), want.at(7, 7));
    assert_eq!(s.temperature_at(30, 25), image.at(30, 25));
    // The image's statistics and its hottest and coldest pixel.
    assert_eq!(s.picture_stats(), want.stats());
    // The whole image's histogram, and the temperatures saved.
    assert_eq!(*s.histogram(None, 16).unwrap(), planck_thermogram::histogram::image(&want, 16).unwrap());
    let csv = TemperatureFormat::Csv(CsvSeparator::Comma);
    assert_eq!(s.temperatures_bytes(csv).unwrap(), planck_thermogram::plain::csv_bytes(&want, CsvSeparator::Comma).unwrap());
    assert_eq!(s.temperatures_bytes(TemperatureFormat::Tiff).unwrap(), planck_thermogram::plain::tiff_bytes(&want).unwrap());
    // Its parameters cleared: the image again.
    s.run("measure.clearParameters", &json!({ "name": "A" })).unwrap();
    assert_eq!(picture_bits(&s), bits(&image));
}

#[test]
fn where_measurements_overlap_the_last_ones_parameters_are_taken() {
    let dir = temp_dir("picture-overlap");
    let path = file(&dir, "wall.jpg");
    let mut s = opened(&path);
    s.run(
        "measure.add",
        &json!({ "items": [
            { "shape": "5,5,10,8", "name": "A", "parameters": { "emissivity": 0.6 } },
            { "shape": "10,8,10,8", "name": "C", "parameters": { "emissivity": 0.3 } },
        ] }),
    )
    .unwrap();
    let c_last = expected(&path, &[((5, 5, 10, 8), 0.6), ((10, 8, 10, 8), 0.3)]);
    assert_eq!(picture_bits(&s), bits(&c_last));
    assert_eq!(s.temperature_at(12, 10), whole(&path, 0.3).at(12, 10), "in both: C's, the later");
    assert_eq!(s.temperature_at(6, 6), whole(&path, 0.6).at(6, 6), "in A only");
    // Each still reads with its own throughout its shape, the part another covers included.
    let a_alone = {
        let mut t = opened(&path);
        t.run("measure.add", &json!({ "items": [{ "shape": "5,5,10,8", "name": "A", "parameters": { "emissivity": 0.6 } }] })).unwrap();
        t.readings()[0].0
    };
    assert_eq!(s.readings()[0].0, a_alone);
    // A removed and added again after C: A's is taken where they overlap.
    s.run("measure.remove", &json!({ "name": "A" })).unwrap();
    s.run("measure.add", &json!({ "items": [{ "shape": "5,5,10,8", "name": "A", "parameters": { "emissivity": 0.6 } }] })).unwrap();
    let a_last = expected(&path, &[((10, 8, 10, 8), 0.3), ((5, 5, 10, 8), 0.6)]);
    assert_eq!(picture_bits(&s), bits(&a_last));
}

#[test]
fn a_measurement_without_local_parameters_reads_the_picture() {
    let dir = temp_dir("picture-plain-measurement");
    let path = file(&dir, "wall.jpg");
    let mut s = opened(&path);
    s.run(
        "measure.add",
        &json!({ "items": [
            { "shape": "0,0,40,30", "name": "Wall" },
            { "shape": "5,5,10,8", "name": "Pipe", "parameters": { "emissivity": 0.6 } },
        ] }),
    )
    .unwrap();
    let want = expected(&path, &[((5, 5, 10, 8), 0.6)]);
    let wall = s.readings()[0].0.expect("a reading");
    let stats = want.stats().unwrap();
    assert_eq!((wall.min, wall.max), (stats.min, stats.max), "the whole picture, the pipe's pixels as the pipe's");
    assert_eq!(*s.histogram(Some(0), 16).unwrap(), *s.histogram(None, 16).unwrap());
    // Moving the pipe moves what the wall reads.
    s.run("measure.setShape", &json!({ "name": "Pipe", "shape": "20,15,10,8" })).unwrap();
    let moved = expected(&path, &[((20, 15, 10, 8), 0.6)]);
    assert_eq!(picture_bits(&s), bits(&moved));
    assert_eq!(s.readings()[0].0.unwrap().mean, {
        let mut t = opened(&path);
        t.run("measure.add", &json!({ "items": [{ "shape": "0,0,40,30" }] })).unwrap();
        let m = t.doc().unwrap().measurements[0].clone();
        m.read(&moved).unwrap().mean
    });
}

#[test]
fn the_colour_scale_follows_the_picture_while_it_follows_the_image() {
    let dir = temp_dir("picture-range");
    let path = file(&dir, "wall.jpg");
    let mut s = opened(&path);
    assert!(s.view().auto_range);
    s.run("measure.add", &json!({ "items": [{ "shape": "5,5,10,8", "name": "A", "parameters": { "emissivity": 0.3 } }] })).unwrap();
    let st = s.picture_stats().unwrap();
    assert_eq!(s.view().range, (st.min, st.max));
    assert_ne!(Some(st), s.doc().unwrap().stats, "the premise: the picture's range is another");
    // A range set by hand stays.
    s.run("range.set", &json!({ "low": 10, "high": 70 })).unwrap();
    s.run("measure.setParameters", &json!({ "name": "A", "emissivity": 0.5 })).unwrap();
    assert_eq!(s.view().range, (10.0, 70.0));
    // Fit to image: the picture's.
    s.run("range.fit", &json!(null)).unwrap();
    let st = s.picture_stats().unwrap();
    assert_eq!(s.view().range, (st.min, st.max));
}

#[test]
fn the_picture_shown_is_composed_again_when_local_parameters_change() {
    let dir = temp_dir("picture-render");
    let path = file(&dir, "wall.jpg");
    let mut s = opened(&path);
    s.run("measure.add", &json!({ "items": [{ "shape": "5,5,10,8", "name": "A" }] })).unwrap();
    s.run("range.set", &json!({ "low": 10, "high": 70 })).unwrap();
    let before = s.render_bytes(RenderFormat::Png).unwrap();
    s.run("measure.setParameters", &json!({ "name": "A", "emissivity": 0.3 })).unwrap();
    let after = s.render_bytes(RenderFormat::Png).unwrap();
    assert_ne!(before, after);
    // Dragged elsewhere (as the viewer does, without a command): composed again too.
    s.drag_shape(0, planck_thermogram::measure::Shape::Area { x: 20.0, y: 15.0, w: 10.0, h: 8.0 }).unwrap();
    assert_ne!(s.render_bytes(RenderFormat::Png).unwrap(), after);
}

#[test]
fn uncertainties_are_those_of_the_parameters_each_pixel_is_read_with() {
    let dir = temp_dir("picture-uncertainty");
    let path = file(&dir, "wall.jpg");
    let mut s = opened(&path);
    s.run("params.uncertainty", &json!({ "emissivity": 0.02 })).unwrap();
    let image_u = s.uncertainty_at(7, 7).expect("an uncertainty");
    s.run(
        "measure.add",
        &json!({ "items": [
            { "shape": "0,0,40,30", "name": "Wall" },
            { "shape": "5,5,10,8", "name": "Pipe", "parameters": { "emissivity": 0.6 } },
        ] }),
    )
    .unwrap();
    let mut with = opened(&path);
    with.run("params.set", &json!({ "emissivity": 0.6 })).unwrap();
    with.run("params.uncertainty", &json!({ "emissivity": 0.02 })).unwrap();
    let inside = s.uncertainty_at(7, 7).expect("an uncertainty");
    assert_eq!(inside, with.uncertainty_at(7, 7).unwrap());
    assert_ne!(inside, image_u, "the premise: another emissivity, another uncertainty");
    assert_eq!(s.uncertainty_at(30, 25), opened_with_u(&path).uncertainty_at(30, 25));
    // The map saved: each pixel's.
    assert_ne!(s.uncertainty_bytes().unwrap(), opened_with_u(&path).uncertainty_bytes().unwrap());
    // A measurement over both: its reading's uncertainty from each pixel's parameters.
    assert!(s.reading_uncertainty(0).is_some(), "the wall's reading has an uncertainty");
}

fn opened_with_u(path: &Path) -> Session {
    let mut s = opened(path);
    s.run("params.uncertainty", &json!({ "emissivity": 0.02 })).unwrap();
    s
}

#[test]
fn the_uncertainty_maps_span_is_its_largest_pixel() {
    let dir = temp_dir("picture-map-top");
    let path = file(&dir, "wall.jpg");
    let mut s = opened(&path);
    s.run("params.uncertainty", &json!({ "emissivity": 0.02 })).unwrap();
    s.run("measure.add", &json!({ "items": [{ "shape": "5,5,4,4", "name": "A", "parameters": { "emissivity": 0.2 } }] })).unwrap();
    let (w, h) = (40, 30);
    let largest =
        (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).filter_map(|(x, y)| s.uncertainty_at(x, y)).map(|b| b.combined_k as f32).fold(0.0, f32::max);
    let (_, top) = s.uncertainty_map_range().unwrap();
    assert!((top - largest).abs() <= largest * 1e-5, "{top} against {largest}");
}

#[test]
fn a_saved_analysis_with_local_parameters_gives_the_range_as_the_file_opens() {
    let dir = temp_dir("picture-sidecar-range");
    let path = file(&dir, "wall.jpg");
    let mut s = opened(&path);
    s.run("measure.add", &json!({ "items": [{ "shape": "5,5,10,8", "name": "A", "parameters": { "emissivity": 0.3 } }] })).unwrap();
    s.run("analysis.save", &json!(null)).unwrap();
    let again = opened(&path);
    let st = again.picture_stats().unwrap();
    assert_ne!(Some(st), again.doc().unwrap().stats, "the premise: the picture's range is another");
    assert_eq!(again.view().range, (st.min, st.max), "without a frame drawn first");
}

#[test]
fn many_measurements_with_the_same_local_parameters_share_one_set() {
    let dir = temp_dir("picture-shared");
    let path = file(&dir, "wall.jpg");
    let mut s = opened(&path);
    let items: Vec<_> = (0..20).map(|i| json!({ "shape": format!("{},{},1,1", i % 40, i / 40), "parameters": { "emissivity": 0.6 } })).collect();
    s.run("measure.add", &json!({ "items": items })).unwrap();
    let want = whole(&path, 0.6);
    for i in 0..20 {
        assert_eq!(s.temperature_at(i, 0), want.at(i, 0));
    }
}

#[test]
fn local_parameters_that_change_nothing_leave_the_picture_the_image() {
    let dir = temp_dir("picture-no-effect");
    // No atmosphere model: a distance changes nothing.
    let b = fixture::Builder::gradient(40, 30, 20.0, 60.0);
    let path = dir.join("plain.jpg");
    std::fs::write(&path, b.jpeg()).unwrap();
    let mut s = opened(&path);
    s.run("measure.add", &json!({ "items": [{ "shape": "0,0,40,30", "name": "Wall" }, { "shape": "5,5,10,8", "name": "A" }] })).unwrap();
    s.run("measure.add", &json!({ "items": [{ "shape": "6,6,4,4", "name": "D", "parameters": { "distance": 5 } }] })).unwrap();
    assert!(matches!(s.picture(), Some(ReadBy::Image(_))), "the distance acts on nothing");
    assert!(matches!(s.read_by(&s.doc().unwrap().measurements[2].clone()), Some(ReadBy::Image(_))));
}
