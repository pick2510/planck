//! Panorama stitching on frames rendered from a synthetic scene round the camera: hot and cold patches with sharp
//! edges over a smooth background, so the rotations the frames were taken at are known.

use std::sync::atomic::AtomicBool;

use crate::fixture::{M, Scene, apply, mul, transpose, ypr};

use planck_thermogram::stitch::{self, Frame, Options, Panorama, Placement};
use planck_thermogram::{SourceFormat, Thermogram, plain};

fn placement(p: &Placement) -> M {
    ypr(p.yaw_deg, p.pitch_deg, p.roll_deg)
}

const W: usize = 128;
const H: usize = 96;
const FOV: f64 = 30.0;

/// A sweep all the way round: 18 frames 20° apart, held by hand (a little pitch and roll each).
fn sweep(scene: &Scene) -> (Vec<M>, Vec<Thermogram>) {
    let truth: Vec<M> = (0..18)
        .map(|k| {
            let k = k as f64;
            ypr(20.0 * k + 0.7 * (k * 1.3).sin(), 1.5 * (k * 0.9).sin(), 1.2 * (k * 1.7).cos())
        })
        .collect();
    let frames = truth.iter().map(|r| scene.frame(W, H, FOV, r)).collect();
    (truth, frames)
}

fn names(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("frame{i:02}.tif")).collect()
}

fn run(frames: &[Thermogram], names: &[String], opts: &Options) -> planck_thermogram::Result<Panorama> {
    let given: Vec<Frame> = frames.iter().zip(names).map(|(t, n)| Frame { name: n, thermogram: t }).collect();
    stitch::stitch(&given, opts, &AtomicBool::new(false))
}

/// How far, at most, a frame's centre or corners land from where the truth puts them, seen from any other placed
/// frame: degrees.
fn worst_displacement(p: &Panorama, truth: &[M], neighbours_only: bool) -> f64 {
    worst_displacement_at(p, truth, neighbours_only, W, H, FOV)
}

/// [`worst_displacement`] for frames of `w × h` pixels, `fov` degrees across.
fn worst_displacement_at(p: &Panorama, truth: &[M], neighbours_only: bool, w: usize, h: usize, fov: f64) -> f64 {
    let placed: Vec<(usize, M)> = p.report.frames.iter().map(|f| (f.frame, placement(f))).collect();
    let (wf, hf) = (w as f64, h as f64);
    let f = wf / 2.0 / (fov.to_radians() / 2.0).tan();
    let rays: Vec<[f64; 3]> = [(0.0, 0.0), (0.0, hf), (wf, 0.0), (wf, hf), (wf / 2.0, hf / 2.0)]
        .iter()
        .map(|&(u, v)| {
            let d = [u - wf / 2.0, v - hf / 2.0, f];
            let n = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            [d[0] / n, d[1] / n, d[2] / n]
        })
        .collect();
    let mut worst = 0.0f64;
    for (i, ri) in &placed {
        for (j, rj) in &placed {
            if neighbours_only && i.abs_diff(*j) != 1 {
                continue;
            }
            let found = mul(&transpose(ri), rj);
            let want = mul(&transpose(&truth[*i]), &truth[*j]);
            for ray in &rays {
                let (a, b) = (apply(&found, *ray), apply(&want, *ray));
                worst = worst.max((a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1.0, 1.0).acos().to_degrees());
            }
        }
    }
    worst
}

#[test]
fn a_sweep_all_the_way_round_is_placed_as_it_was_shot_and_closes() {
    let scene = Scene::new(7);
    let (truth, frames) = sweep(&scene);
    let p = run(&frames, &names(frames.len()), &Options::default()).unwrap();
    let r = &p.report;
    assert_eq!(r.frames.len(), 18, "{:?}", r.left_out);
    assert!(r.left_out.is_empty());
    assert!(r.full_circle);
    assert!((r.span_deg[0] - 360.0).abs() < 1e-6);
    // Each frame placed against the next within a pixel (30° over 128 pixels), and any against any other, all the
    // way round, within three.
    let pixel = FOV / W as f64;
    let next = worst_displacement(&p, &truth, true);
    assert!(next < pixel, "frames land up to {next}° from where they should against the next (a pixel is {pixel}°)");
    let any = worst_displacement(&p, &truth, false);
    assert!(any < 3.0 * pixel, "frames land up to {any}° from where they should (a pixel is {pixel}°)");
    // The first and last frames were joined too (the circle closed by a pair, not only by the chain).
    assert!(r.pairs.iter().any(|q| q.accepted && ((q.a, q.b) == (0, 17) || (q.a, q.b) == (17, 0))));
    // Frames of one scene measured alike: they agree where they overlap (the patches' edges aside).
    for q in r.pairs.iter().filter(|q| q.accepted) {
        assert!(q.disagreement.unwrap().median_k < 0.5, "{q:?}");
    }
    assert_eq!(p.thermogram.width() * p.thermogram.height(), p.source.len());
    // A panorama, said as such (and as its TIFF says when read back); no lens's field of view, as its pixels are
    // angles of an equirectangular grid.
    assert!(stitch::is_panorama(&p.thermogram));
    assert!(p.thermogram.metadata.notes[0].starts_with("panorama stitched by planck from 18 frames"), "{:?}", p.thermogram.metadata.notes);
    assert_eq!(p.thermogram.metadata.field_of_view_deg, None);
}

#[test]
fn each_pixel_holds_a_value_its_nearest_frame_measured() {
    let scene = Scene::new(11);
    let (_, all) = sweep(&scene);
    let frames: Vec<Thermogram> = all.into_iter().take(6).collect();
    let p = run(&frames, &names(6), &Options::default()).unwrap();
    let r = &p.report;
    assert_eq!(r.frames.len(), 6);
    assert!(!r.full_circle);
    let rot: Vec<(usize, M)> = r.frames.iter().map(|f| (f.frame, placement(f))).collect();
    let f = W as f64 / 2.0 / (FOV.to_radians() / 2.0).tan();
    let (w, h) = (p.thermogram.width(), p.thermogram.height());
    let step_x = r.span_deg[0] / w as f64;
    let mut checked = 0;
    for y in (0..h).step_by(7) {
        for x in (0..w).step_by(13) {
            let i = y * w + x;
            let source = p.source[i];
            let value = p.thermogram.celsius()[i];
            // The frame whose centre is nearest, among those that saw the direction.
            // Longitudes as the placements' yaws count them: from the panorama's first column.
            let lon = ((x as f64 + 0.5) * step_x).to_radians();
            let lat = (r.origin_deg[1] - (y as f64 + 0.5) * r.degrees_per_pixel).to_radians();
            let world = [lat.cos() * lon.sin(), -lat.sin(), lat.cos() * lon.cos()];
            let nearest = rot
                .iter()
                .filter_map(|(k, m)| {
                    let d = apply(&transpose(m), world);
                    if d[2] <= 0.0 {
                        return None;
                    }
                    let (u, v) = (W as f64 / 2.0 + f * d[0] / d[2], H as f64 / 2.0 + f * d[1] / d[2]);
                    (u >= 0.0 && v >= 0.0 && u < W as f64 && v < H as f64).then_some((*k, d[2], u, v))
                })
                .max_by(|a, b| a.1.total_cmp(&b.1));
            match nearest {
                None => assert!(value.is_nan() && source == u8::MAX, "({x},{y}) seen by no frame holds {value}"),
                Some((k, _, u, v)) => {
                    assert_eq!(usize::from(source), k, "({x},{y})");
                    // The reading of the pixel the direction falls on (either side of a pixel's edge, where the
                    // placements, rounded as the report gives them, may put it).
                    let near = |c: f64, n: usize| [c - 1e-6, c + 1e-6].map(|c| (c.max(0.0) as usize).min(n - 1));
                    let readings: Vec<f32> = near(v, H).iter().flat_map(|&py| near(u, W).map(|px| frames[k].celsius()[py * W + px])).collect();
                    assert!(readings.iter().any(|r| r.to_bits() == value.to_bits()), "({x},{y}): {value}, not frame {k}'s {readings:?}");
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 500, "{checked}");
}

#[test]
fn a_few_frames_given_out_of_order_are_placed_alike() {
    let scene = Scene::new(3);
    let (truth, all) = sweep(&scene);
    let pick = [0usize, 1, 2, 3, 4, 5];
    let order = [3usize, 0, 5, 1, 4, 2];
    let frames: Vec<Thermogram> = order.iter().map(|&k| all[pick[k]].clone()).collect();
    let truth: Vec<M> = order.iter().map(|&k| truth[pick[k]]).collect();
    let p = run(&frames, &names(6), &Options::default()).unwrap();
    assert_eq!(p.report.frames.len(), 6, "{:?}", p.report.left_out);
    let worst = worst_displacement(&p, &truth, false);
    assert!(worst < 2.0 * FOV / W as f64, "{worst}°");
}

#[test]
fn a_frame_of_another_scene_is_left_out_and_named() {
    let scene = Scene::new(5);
    let (_, all) = sweep(&scene);
    let mut frames: Vec<Thermogram> = all.into_iter().take(4).collect();
    frames.insert(2, Scene::new(999).frame(W, H, FOV, &ypr(0.0, 0.0, 0.0)));
    let names = names(5);
    let p = run(&frames, &names, &Options::default()).unwrap();
    assert_eq!(p.report.left_out, vec![(2, names[2].clone())]);
    assert_eq!(p.report.frames.len(), 4);
    assert!(p.report.notes.iter().any(|n| n.starts_with("left out") && n.contains(&names[2])), "{:?}", p.report.notes);
    assert!(p.source.iter().all(|&s| s != 2));
}

/// A match must stand clear of the best other one: by share (a repeating facade) and by a lead in score (a weak match
/// among others nearly as good); either alone is not enough.
#[test]
fn a_match_must_stand_clear_of_the_runner_up() {
    use stitch::{MAX_RUNNER_UP, MIN_LEAD, clear_of_runner_up};
    assert!(clear_of_runner_up(None, None));
    assert!(clear_of_runner_up(Some(MAX_RUNNER_UP), Some(MIN_LEAD)));
    // Within the share, but too close.
    assert!(!clear_of_runner_up(Some(MAX_RUNNER_UP), Some(MIN_LEAD * 0.9)));
    // Far enough behind, but too near in share.
    assert!(!clear_of_runner_up(Some(MAX_RUNNER_UP + 0.01), Some(MIN_LEAD * 2.0)));
}

#[test]
fn frames_that_measured_alike_surfaces_differently_are_flagged() {
    let mut scene = Scene::new(9);
    let (_, all) = sweep(&scene);
    let mut frames: Vec<Thermogram> = all.into_iter().take(3).collect();
    // The middle frame read 3 K warmer (as a camera drifting between shots would).
    scene.offset = 3.0;
    let (truth, _) = sweep(&Scene::new(9));
    frames[1] = scene.frame(W, H, FOV, &truth[1]);
    let p = run(&frames, &names(3), &Options::default()).unwrap();
    assert_eq!(p.report.frames.len(), 3);
    for q in p.report.pairs.iter().filter(|q| q.accepted) {
        let d = q.disagreement.unwrap();
        if q.a == 1 || q.b == 1 {
            assert!((d.median_k - 3.0).abs() < 0.2, "{q:?}");
        }
    }
    let flagged = p.report.notes.iter().filter(|n| n.contains("disagree by a median of 3.0 K")).count();
    assert_eq!(flagged, 2, "{:?}", p.report.notes);
}

#[test]
fn frames_without_a_field_of_view_need_one_given() {
    let scene = Scene::new(2);
    let (_, all) = sweep(&scene);
    let mut frames: Vec<Thermogram> = all.into_iter().take(3).collect();
    for t in &mut frames {
        t.metadata.field_of_view_deg = None;
    }
    let e = run(&frames, &names(3), &Options::default()).unwrap_err().to_string();
    assert!(e.contains("field of view") && e.contains("fov"), "{e}");
    let p = run(&frames, &names(3), &Options { fov_deg: Some(30.0), ..Options::default() }).unwrap();
    assert_eq!(p.report.frames.len(), 3);
    assert!(p.report.frames.iter().all(|f| (f.fov_deg - 30.0).abs() < 1e-9));
}

#[test]
fn stitching_stops_when_asked() {
    let scene = Scene::new(4);
    let (_, all) = sweep(&scene);
    let given: Vec<String> = names(4);
    let frames: Vec<Frame> = all.iter().take(4).zip(&given).map(|(t, n)| Frame { name: n, thermogram: t }).collect();
    let e = stitch::stitch(&frames, &Options::default(), &AtomicBool::new(true)).unwrap_err().to_string();
    assert!(e.contains("stopped"), "{e}");
}

#[test]
fn a_panorama_tiff_keeps_its_temperatures_and_says_what_it_was_made_from() {
    let scene = Scene::new(8);
    let (_, all) = sweep(&scene);
    let frames: Vec<Thermogram> = all.into_iter().take(3).collect();
    let mut names = names(3);
    // Any name survives the record, which a TIFF holds as ASCII.
    names[1] = "Bild ä 100%\t.tif".to_owned();
    // Spaces at either end too.
    names[2] = " frame two.tif ".to_owned();
    let p = run(&frames, &names, &Options::default()).unwrap();
    let record = p.record(&[Some("ab".repeat(32)), None, None]);
    assert!(record.is_ascii());
    let bytes = plain::panorama_tiff_bytes(&p.thermogram, &record).unwrap();
    let back = Thermogram::from_bytes(&bytes).unwrap();
    assert_eq!(back.format, SourceFormat::Tiff);
    assert_eq!(back.celsius().len(), p.thermogram.celsius().len());
    assert!(back.celsius().iter().zip(p.thermogram.celsius()).all(|(a, b)| a.to_bits() == b.to_bits()));
    let note = back.metadata.notes.iter().find(|n| n.starts_with("panorama stitched by planck from 3 frames")).unwrap();
    assert!(note.contains("(frame00.tif, Bild ä 100%\t.tif,  frame two.tif )"), "{note}");
    let span = format!("spanning {:.0}° × {:.0}°", p.report.span_deg[0], p.report.span_deg[1]);
    assert!(note.contains(&span), "{note}");
    assert_eq!(back.metadata.field_of_view_deg, None);
    assert!(stitch::is_panorama(&back));
    // A description declaring far more bytes than the file holds (or than a record takes) is passed over unread:
    // the temperatures are read, as a plain TIFF's.
    let mut huge = bytes.clone();
    let at = huge.windows(4).position(|w| w == [0x0E, 0x01, 0x02, 0x00]).unwrap();
    huge[at + 4..at + 8].copy_from_slice(&500_000_000u32.to_le_bytes());
    let plain = Thermogram::from_bytes(&huge).unwrap();
    assert!(!stitch::is_panorama(&plain));
    assert_eq!(plain.celsius().len(), p.thermogram.celsius().len());
    // Only a panorama record is written as one.
    assert!(plain::panorama_tiff_bytes(&p.thermogram, "something else").is_err());
    // A record whose lines end in CR LF is one still.
    let crlf = plain::panorama_tiff_bytes(&p.thermogram, &record.replace('\n', "\r\n")).unwrap();
    assert!(stitch::is_panorama(&Thermogram::from_bytes(&crlf).unwrap()));
    // Text that merely starts with the words, or a record cut short, leaves an ordinary TIFF (sizes measurable).
    let cut = record.lines().filter(|l| !l.starts_with("frame: frame00")).collect::<Vec<_>>().join("\n");
    for text in ["planck panorama of the barn, shot from the road".to_owned(), cut] {
        let t = Thermogram::from_bytes(&plain::panorama_tiff_bytes(&p.thermogram, &text).unwrap()).unwrap();
        assert!(!stitch::is_panorama(&t), "{text}");
    }
}

#[test]
fn stitching_refuses_what_it_cannot_join_without_panicking() {
    let scene = Scene::new(6);
    let (truth, all) = sweep(&scene);
    let two: Vec<Thermogram> = all.iter().take(2).cloned().collect();
    let err = |frames: &[Thermogram], opts: Options| run(frames, &names(frames.len()), &opts).unwrap_err().to_string();
    assert!(err(&two[..1], Options::default()).contains("at least two"));
    for fov in [0.0, 179.0, f32::NAN, f32::INFINITY] {
        assert!(err(&two, Options { fov_deg: Some(fov), ..Options::default() }).contains("field of view"), "{fov}");
    }
    for min_overlap in [0.0, 0.95, f32::NAN] {
        assert!(err(&two, Options { min_overlap, ..Options::default() }).contains("overlap"), "{min_overlap}");
    }
    let blank = |w: usize, h: usize, c: f32| {
        let mut t = Thermogram::new(w, h, vec![c; w * h], SourceFormat::Tiff).unwrap();
        t.metadata.field_of_view_deg = Some(30.0);
        t
    };
    // Nothing to match: no temperatures, the same temperature everywhere, too small.
    assert!(err(&[blank(W, H, f32::NAN), blank(W, H, f32::NAN)], Options::default()).contains("no temperatures"));
    assert!(err(&[blank(W, H, 20.0), blank(W, H, 20.0)], Options::default()).contains("could be joined"));
    assert!(err(&[blank(1, 1, 20.0), blank(1, 1, 20.0)], Options::default()).contains("too small"));
    let many: Vec<Thermogram> = (0..65).map(|_| blank(16, 12, 20.0)).collect();
    assert!(err(&many, Options::default()).contains("at most 64"));
    // The most frames, none matching: refused in bounded time.
    let start = std::time::Instant::now();
    assert!(err(&many[..64], Options::default()).contains("could be joined"));
    assert!(start.elapsed().as_secs() < 30);
    // Frames of different sizes and fields of view from one scene still join.
    let small = scene.frame(96, 72, 34.0, &truth[1]);
    let p = run(&[all[0].clone(), small], &names(2), &Options::default()).unwrap();
    assert_eq!(p.report.frames.len(), 2);
}

#[test]
fn small_frames_stitch_and_mix_with_larger_ones() {
    let scene = Scene::new(11);
    let truth: Vec<M> = (0..4).map(|k| ypr(15.0 * f64::from(k), 0.3 * f64::from(k), 0.0)).collect();
    // A Lepton-class 80 × 60 and 64 × 48, alone; then one among larger frames.
    for (w, h) in [(80, 60), (64, 48)] {
        let frames: Vec<Thermogram> = truth.iter().map(|r| scene.frame(w, h, FOV, r)).collect();
        let p = run(&frames, &names(4), &Options::default()).unwrap();
        assert_eq!(p.report.frames.len(), 4, "{w}×{h}: {:?}", p.report.left_out);
    }
    let frames: Vec<Thermogram> =
        truth.iter().enumerate().map(|(k, r)| if k == 1 { scene.frame(64, 48, FOV, r) } else { scene.frame(W, H, FOV, r) }).collect();
    let p = run(&frames, &names(4), &Options::default()).unwrap();
    assert_eq!(p.report.frames.len(), 4, "{:?}", p.report.left_out);
}

#[test]
fn a_smaller_group_joined_only_among_itself_is_left_out() {
    let scene = Scene::new(13);
    let yaws = [0.0, 15.0, 30.0, 180.0, 195.0];
    let frames: Vec<Thermogram> = yaws.iter().map(|&y| scene.frame(W, H, FOV, &ypr(y, 0.0, 0.0))).collect();
    let p = run(&frames, &names(5), &Options::default()).unwrap();
    let r = &p.report;
    assert_eq!(r.left_out.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [3, 4]);
    // Their pair, though matched, is not one of the panorama's, nor are they said to disagree.
    assert!(r.pairs.iter().filter(|q| q.accepted).all(|q| q.a < 3 && q.b < 3), "{:?}", r.pairs);
    assert!(!r.notes.iter().any(|n| n.contains("frame03.tif and") || n.contains("and frame04.tif")), "{:?}", r.notes);
    assert!(r.notes.iter().any(|n| n.starts_with("left out, as none of the frames placed could be joined to them: frame03.tif, frame04.tif")));
}

#[test]
fn a_partial_sweep_shot_pitched_up_stays_level() {
    let scene = Scene::new(17);
    // Level, pitched 20° up, turned through 80°: placed as shot, not on a tilted circle (pitch and roll varying).
    let frames: Vec<Thermogram> = (0..5).map(|k| scene.frame(W, H, FOV, &ypr(20.0 * f64::from(k), 20.0, 0.0))).collect();
    let p = run(&frames, &names(5), &Options::default()).unwrap();
    assert_eq!(p.report.frames.len(), 5);
    for f in &p.report.frames {
        assert!((f.pitch_deg - 20.0).abs() < 0.5 && f.roll_deg.abs() < 0.5, "{:#?}", p.report.frames);
    }
}

#[test]
fn a_panorama_and_frames_of_extreme_shape_are_not_frames() {
    let scene = Scene::new(19);
    let frames: Vec<Thermogram> = (0..2).map(|k| scene.frame(W, H, FOV, &ypr(15.0 * f64::from(k), 0.0, 0.0))).collect();
    let p = run(&frames, &names(2), &Options::default()).unwrap();
    let tiff = plain::panorama_tiff_bytes(&p.thermogram, &p.record(&[None, None])).unwrap();
    let pano = Thermogram::from_bytes(&tiff).unwrap();
    let e = run(&[pano, frames[0].clone()], &names(2), &Options::default()).unwrap_err().to_string();
    assert!(e.contains("is a panorama already"), "{e}");
    // As it is made too, not only once saved and read back.
    let e =
        run(&[p.thermogram.clone(), frames[0].clone()], &names(2), &Options { fov_deg: Some(30.0), ..Default::default() }).unwrap_err().to_string();
    assert!(e.contains("is a panorama already"), "{e}");
    // 16 × 4000 at 10° would be some 175° tall: refused at once, not searched for minutes.
    let tall: Vec<Thermogram> =
        (0..2).map(|_| Thermogram::new(16, 4000, (0..64_000).map(|i| (i % 97) as f32).collect(), SourceFormat::Tiff).unwrap()).collect();
    let started = std::time::Instant::now();
    let e = run(&tall, &names(2), &Options { fov_deg: Some(10.0), ..Default::default() }).unwrap_err().to_string();
    assert!(e.contains("4 times"), "{e}");
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    let narrow: Vec<Thermogram> =
        (0..2).map(|_| Thermogram::new(16, 64, (0..1024).map(|i| (i % 7) as f32).collect(), SourceFormat::Tiff).unwrap()).collect();
    let e = run(&narrow, &names(2), &Options { fov_deg: Some(150.0), ..Default::default() }).unwrap_err().to_string();
    assert!(e.contains("too wide for its shape"), "{e}");
}

#[test]
fn a_narrow_frame_joins_a_wide_one_it_lies_in() {
    let scene = Scene::new(3);
    // 60° across, and a strip 20° across and 5° up: too narrow for the coarsest cells, so the two are searched on
    // a level both have; its overlap is all of it, never more.
    let frames = [scene.frame(W, H, 60.0, &ypr(0.0, 0.0, 0.0)), scene.frame(128, 32, 20.0, &ypr(8.0, 3.0, 0.0))];
    let p = run(&frames, &names(2), &Options::default()).unwrap();
    assert_eq!(p.report.frames.len(), 2, "{:?}", p.report.pairs);
    let pair = p.report.pairs.iter().find(|q| q.accepted).unwrap();
    assert!(pair.overlap > 0.9 && pair.overlap <= 1.0, "{pair:?}");
    let narrow = p.report.frames.iter().find(|f| f.frame == 1).unwrap();
    let wide = p.report.frames.iter().find(|f| f.frame == 0).unwrap();
    let pixel = 20.0 / 128.0;
    assert!((narrow.yaw_deg - wide.yaw_deg - 8.0).abs() < 2.0 * pixel, "{:#?}", p.report.frames);
    assert!((narrow.pitch_deg - wide.pitch_deg - 3.0).abs() < 2.0 * pixel, "{:#?}", p.report.frames);
}

#[test]
fn a_frame_too_narrow_beside_the_widest_is_refused_with_the_reason() {
    let scene = Scene::new(3);
    // 60° across and a strip 3° across, 64 × 16 pixels: at the wide frame's finest detail the strip is under four
    // cells tall, too few to be told from anywhere else. Refused, not matched by chance or failed without a word.
    let frames = [scene.frame(256, 192, 60.0, &ypr(0.0, 0.0, 0.0)), scene.frame(64, 16, 3.0, &ypr(6.0, 2.0, 0.0))];
    let e = run(&frames, &names(2), &Options::default()).unwrap_err().to_string();
    assert!(e.contains("frame01.tif is too narrow beside the others"), "{e}");
}

#[test]
fn the_overlap_is_the_same_either_way_round() {
    let scene = Scene::new(5);
    // Frames of very different resolution: the overlap is of the pictures, not of where the cells' centres are.
    let fine = scene.frame(160, 120, FOV, &ypr(0.0, 0.0, 0.0));
    let coarse = scene.frame(24, 18, FOV, &ypr(18.0, 0.0, 0.0));
    let overlap = |frames: &[Thermogram]| {
        let p = run(frames, &names(2), &Options::default()).unwrap();
        let pair = p.report.pairs.iter().find(|q| q.accepted).cloned();
        pair.unwrap_or_else(|| panic!("{:?}", p.report.pairs)).overlap
    };
    let (one, other) = (overlap(&[fine.clone(), coarse.clone()]), overlap(&[coarse, fine]));
    // Alike either way round (each found the turn on its own, so not to the last digit); 12° of 30° across, all the
    // way up, less half a coarse cell where the cells' centres end.
    assert!((one - other).abs() < 0.02, "{one} {other}");
    assert!((one - 0.4).abs() < 0.06 && (other - 0.4).abs() < 0.06, "{one} {other}");
}

#[test]
fn frames_diagonal_to_one_another_are_matched_corner_to_corner() {
    let scene = Scene::new(29);
    // Square frames stepped 10° across and 10° up: the first and last overlap only near their corners.
    let frames: Vec<Thermogram> = [0.0, 10.0, 20.0].iter().map(|&d| scene.frame(96, 96, FOV, &ypr(d, d, 0.0))).collect();
    let p = run(&frames, &names(3), &Options::default()).unwrap();
    assert_eq!(p.report.frames.len(), 3, "{:?}", p.report.pairs);
    assert!(p.report.pairs.iter().any(|q| (q.a, q.b) == (0, 2)), "{:?}", p.report.pairs);
}

#[test]
fn frames_one_above_another_are_matched_up_and_down_too() {
    let scene = Scene::new(29);
    // Tall frames (30° across, some 56° up) shot upwards: the first and last overlap up and down, though farther
    // apart than they are wide, and are matched as well as each with the next.
    let frames: Vec<Thermogram> = [0.0, 17.5, 35.0].iter().map(|&p| scene.frame(64, 128, FOV, &ypr(0.0, p, 0.0))).collect();
    let p = run(&frames, &names(3), &Options::default()).unwrap();
    assert_eq!(p.report.frames.len(), 3, "{:?}", p.report.pairs);
    assert!(p.report.pairs.iter().any(|q| (q.a, q.b) == (0, 2)), "{:?}", p.report.pairs);
}

#[test]
fn frames_holding_too_many_pixels_together_are_refused_at_once() {
    let big = |seed: usize| {
        let mut t = Thermogram::new(4100, 4100, (0..4100 * 4100).map(|i| ((i * seed) % 101) as f32).collect(), SourceFormat::Tiff).unwrap();
        t.metadata.field_of_view_deg = Some(30.0);
        t
    };
    let started = std::time::Instant::now();
    let e = run(&[big(3), big(7)], &names(2), &Options::default()).unwrap_err().to_string();
    assert!(e.contains("million pixels") && e.contains("give fewer"), "{e}");
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}

#[test]
fn a_full_circle_refines_a_field_of_view_given_wrong() {
    // A sweep all the way round as `sweep`, in fewer, smaller and wider frames (12 of 96 × 72, 45° across, 30° apart);
    // the second pitched up 15° (turning about the vertical, its frames turn less about their own up).
    let (fov, w) = (45.0, 96usize);
    let scene = Scene::new(4);
    let sweep_at = |pitch: f64| -> Vec<M> {
        (0..12)
            .map(|k| {
                let k = k as f64;
                ypr(30.0 * k + 0.7 * (k * 1.3).sin(), pitch + 1.5 * (k * 0.9).sin(), 1.2 * (k * 1.7).cos())
            })
            .collect()
    };
    let names = names(12);
    let mut last = Vec::new();
    for (given, pitch) in [(fov * 0.93, 0.0), (fov * 1.07, 15.0)] {
        let truth = sweep_at(pitch);
        let frames: Vec<Thermogram> = truth.iter().map(|r| scene.frame(w, 72, fov, r)).collect();
        let p = run(&frames, &names, &Options { fov_deg: Some(given as f32), refine_fov: true, ..Options::default() }).unwrap();
        let r = p.report.fov_refined.expect("refined");
        assert!((r.given_deg - given).abs() < 1e-3);
        // Far nearer the truth than the one given, and every frame's.
        assert!((r.found_deg - fov).abs() < (given - fov).abs() / 10.0, "{r:?}");
        assert!(p.report.frames.iter().all(|f| (f.fov_deg - r.found_deg).abs() < 1e-3));
        // With the one given, the turns round the circle fell short, or went beyond, as far as it was off.
        assert!((r.turning_deg / 360.0 - given / fov).abs() < (given / fov - 1.0).abs() / 4.0, "{r:?}");
        assert!(p.report.full_circle);
        assert!(p.report.notes.iter().any(|n| n.starts_with("field of view refined from the full circle")));
        // The frames land where they were shot, as with the right one given (within three pixels any against any).
        let any = worst_displacement_at(&p, &truth, false, w, 72, fov);
        assert!(any < 3.0 * fov / w as f64, "frames land up to {any}° from where they should");
        last = frames;
    }
    // Not all the way round: nothing to refine from, and said so.
    let some = &last[..5];
    let opts = Options { fov_deg: Some(fov as f32), refine_fov: true, ..Options::default() };
    let p = run(some, &names[..5], &opts).unwrap();
    assert!(p.report.fov_refined.is_none());
    assert!(p.report.notes.iter().any(|n| n.contains("not refined")), "{:?}", p.report.notes);
    // Stitched at the one started from.
    assert!(p.report.frames.iter().all(|f| (f.fov_deg - fov).abs() < 1e-3));
    // Nothing to start from: refused, naming what to give.
    let mut bare: Vec<Thermogram> = last[..3].to_vec();
    for t in &mut bare {
        t.metadata.field_of_view_deg = None;
    }
    let e = run(&bare, &names[..3], &Options { refine_fov: true, ..Options::default() }).unwrap_err().to_string();
    assert!(e.contains("fov"), "{e}");
}

#[test]
fn each_pixel_names_the_frame_it_came_from_and_its_tiff_keeps_that() {
    let scene = Scene::new(8);
    let (_, all) = sweep(&scene);
    let frames: Vec<Thermogram> = all.into_iter().take(4).collect();
    let names = names(4);
    let p = run(&frames, &names, &Options::default()).unwrap();
    let t = &p.thermogram;
    let f = t.panorama_frames().expect("a panorama knows each pixel's frame");
    // The frames as the record lists those placed.
    assert_eq!(f.names(), p.report.frames.iter().map(|q| q.name.clone()).collect::<Vec<_>>());
    assert_eq!(f.index().len(), t.celsius().len());
    for (i, (&source, c)) in p.source.iter().zip(t.celsius()).enumerate() {
        let (x, y) = (i % t.width(), i / t.width());
        let named = t.panorama_frame_at(x, y);
        // The frame whose temperature the pixel holds, by name; none where no frame measured it.
        assert_eq!(named, names.get(usize::from(source)).map(String::as_str), "pixel {x}, {y}");
        assert_eq!(named.is_none(), c.is_nan(), "pixel {x}, {y}");
    }
    assert_eq!(t.panorama_frame_at(t.width(), 0), None);
    // Kept by its TIFF, and by a TIFF written of its temperatures again.
    let bytes = plain::panorama_tiff_bytes(t, &p.record(&[None, None, None, None])).unwrap();
    let back = Thermogram::from_bytes(&bytes).unwrap();
    assert_eq!(back.panorama_frames(), Some(f));
    let again = Thermogram::from_bytes(&plain::tiff_bytes(&back).unwrap()).unwrap();
    assert_eq!(again.panorama_frames(), Some(f));
    // The temperatures are still the TIFF's first page: a reader of one page gets them.
    let mut first = tiff::decoder::Decoder::new(std::io::Cursor::new(&bytes)).unwrap();
    let tiff::decoder::DecodingResult::F32(v) = first.read_image().unwrap() else { panic!("not 32-bit float") };
    assert!(v.iter().zip(t.celsius()).all(|(a, b)| a.to_bits() == b.to_bits()));
    // An image that is no panorama names none.
    assert!(frames[0].panorama_frames().is_none() && frames[0].panorama_frame_at(0, 0).is_none());
}

#[test]
fn a_frames_page_that_does_not_fit_its_panorama_is_passed_over() {
    let scene = Scene::new(8);
    let (_, all) = sweep(&scene);
    let frames: Vec<Thermogram> = all.into_iter().take(3).collect();
    let p = run(&frames, &names(3), &Options::default()).unwrap();
    let t = &p.thermogram;
    let record = p.record(&[None, None, None]);
    let (w, h) = (t.width() as u32, t.height() as u32);
    // The temperatures with the record, then a second page as given.
    let with_page = |pw: u32, ph: u32, description: &str, values: &[u8]| {
        use tiff::encoder::{TiffEncoder, colortype};
        use tiff::tags::Tag;
        let mut out = std::io::Cursor::new(Vec::new());
        let mut enc = TiffEncoder::new(&mut out).unwrap();
        let mut image = enc.new_image::<colortype::Gray32Float>(w, h).unwrap();
        image.encoder().write_tag(Tag::ImageDescription, record.as_str()).unwrap();
        image.write_data(t.celsius()).unwrap();
        let mut page = enc.new_image::<colortype::Gray8>(pw, ph).unwrap();
        page.encoder().write_tag(Tag::ImageDescription, description).unwrap();
        page.write_data(values).unwrap();
        Thermogram::from_bytes(&out.into_inner()).unwrap()
    };
    let n = t.celsius().len();
    let placed = p.report.frames.len() as u8;
    let good = with_page(w, h, "planck panorama frames", &vec![0; n]);
    assert!(good.panorama_frames().is_some());
    // A frame the record doesn't list, another size, or another page: still the panorama, without the frames.
    for t in [
        with_page(w, h, "planck panorama frames", &vec![placed; n]),
        with_page(w, h - 1, "planck panorama frames", &vec![0; n - w as usize]),
        with_page(w, h, "a mask", &vec![0; n]),
    ] {
        assert!(stitch::is_panorama(&t));
        assert!(t.panorama_frames().is_none());
        assert!(t.panorama_frame_at(0, 0).is_none());
    }
    // A record listing 256 frames: the 256th is never a pixel's, 255 being none.
    let mut many: Vec<String> = record.lines().map(|l| if l.starts_with("frames: ") { "frames: 256".to_owned() } else { l.to_owned() }).collect();
    many.extend((placed as usize..256).map(|k| format!("frame: extra{k}")));
    let many = many.join("\n");
    let t = {
        use tiff::encoder::{TiffEncoder, colortype};
        use tiff::tags::Tag;
        let mut out = std::io::Cursor::new(Vec::new());
        let mut enc = TiffEncoder::new(&mut out).unwrap();
        let mut image = enc.new_image::<colortype::Gray32Float>(w, h).unwrap();
        image.encoder().write_tag(Tag::ImageDescription, many.as_str()).unwrap();
        image.write_data(t.celsius()).unwrap();
        let mut page = enc.new_image::<colortype::Gray8>(w, h).unwrap();
        page.encoder().write_tag(Tag::ImageDescription, "planck panorama frames").unwrap();
        page.write_data(&vec![stitch::PanoramaFrames::NONE; n]).unwrap();
        Thermogram::from_bytes(&out.into_inner()).unwrap()
    };
    assert_eq!(t.panorama_frames().map(|f| f.names().len()), Some(256));
    assert_eq!(t.panorama_frame_at(0, 0), None);
}

#[test]
fn the_seams_are_every_edge_between_two_frames_and_no_other() {
    let scene = Scene::new(8);
    let (_, all) = sweep(&scene);
    let frames: Vec<Thermogram> = all.into_iter().take(4).collect();
    let p = run(&frames, &names(4), &Options::default()).unwrap();
    let t = &p.thermogram;
    let f = t.panorama_frames().unwrap();
    let (w, h) = (t.width(), t.height());
    let none = stitch::PanoramaFrames::NONE;
    let at = |x: usize, y: usize| f.index()[y * w + x];
    // Each unit edge the seams run along: (x, y, down) is the edge from (x, y) one pixel down, else across.
    let mut drawn = std::collections::HashSet::new();
    for [(x0, y0), (x1, y1)] in f.seams() {
        assert!(x0 == x1 || y0 == y1, "a seam runs straight");
        if x0 == x1 {
            assert!(y1 > y0);
            for y in y0..y1 {
                assert!(drawn.insert((x0, y, true)), "drawn once");
            }
        } else {
            assert!(x1 > x0);
            for x in x0..x1 {
                assert!(drawn.insert((x, y0, false)), "drawn once");
            }
        }
    }
    let mut between = std::collections::HashSet::new();
    for y in 0..h {
        for x in 0..w {
            let here = at(x, y);
            if x > 0 && here != none && at(x - 1, y) != none && here != at(x - 1, y) {
                between.insert((x, y, true));
            }
            if y > 0 && here != none && at(x, y - 1) != none && here != at(x, y - 1) {
                between.insert((x, y, false));
            }
        }
    }
    assert!(!between.is_empty(), "frames that overlap meet somewhere");
    assert_eq!(drawn, between);
}

#[test]
fn seams_taken_every_few_pixels_are_the_seams_of_those_pixels() {
    let scene = Scene::new(8);
    let (_, all) = sweep(&scene);
    let frames: Vec<Thermogram> = all.into_iter().take(4).collect();
    let p = run(&frames, &names(4), &Options::default()).unwrap();
    let f = p.thermogram.panorama_frames().unwrap();
    let (w, h) = (p.thermogram.width(), p.thermogram.height());
    assert_eq!(f.seams_every(1), f.seams());
    assert_eq!(f.seams_every(0), f.seams());
    // At most so many: all of them when they fit, else none.
    let all = f.seams().len();
    assert_eq!(f.seams_at_most(1, all), Some(f.seams()));
    assert_eq!(f.seams_at_most(1, all - 1), None);
    for step in [2, 3, 8] {
        let coarse = f.seams_every(step);
        assert!(!coarse.is_empty() && coarse.len() < f.seams().len(), "fewer runs at step {step}");
        for [(x0, y0), (x1, y1)] in coarse {
            // On the coarse grid's lines, inside the panorama, straight.
            assert!(x0 <= w && x1 <= w && y0 <= h && y1 <= h);
            assert!((x0 == x1 && x0 % step == 0 && y0 % step == 0) || (y0 == y1 && y0 % step == 0 && x0 % step == 0));
            // A run down a column line separates the two coarse pixels beside it at its start: different frames.
            let at = |x: usize, y: usize| f.index()[y * w + x];
            if x0 == x1 {
                assert_ne!(at(x0 - step, y0), at(x0, y0));
            } else {
                assert_ne!(at(x0, y0 - step), at(x0, y0));
            }
        }
    }
}

#[test]
fn a_lens_distortion_is_estimated_from_the_overlaps_and_corrected() {
    // Six frames of 128 × 96, 50° across, 32° apart, through a lens with barrel distortion drawing the corners 6 % in.
    let (fov, w, h, corner) = (50.0, 128usize, 96usize, -0.06);
    let scene = Scene::new(9);
    let truth: Vec<M> = (0..6)
        .map(|k| {
            let k = k as f64;
            ypr(32.0 * k + 0.5 * (k * 1.3).sin(), 1.0 * (k * 0.9).sin(), 0.8 * (k * 1.7).cos())
        })
        .collect();
    let frames: Vec<Thermogram> = truth.iter().map(|r| scene.frame_through(w, h, fov, r, corner)).collect();
    let names = names(6);
    let plain = run(&frames, &names, &Options::default()).unwrap();
    assert_eq!(plain.report.distortion, 0.0);
    assert!(plain.report.notes.iter().any(|n| n.starts_with("lens distortion is not corrected")));
    let p = run(&frames, &names, &Options { estimate_distortion: true, ..Options::default() }).unwrap();
    let fit = p.report.distortion_fit.expect("estimated");
    // Found within a third of it, and the overlaps agree better with it.
    assert!((fit.corner - corner).abs() < corner.abs() / 3.0, "{fit:?}");
    assert!(fit.score_with > fit.score_without, "{fit:?}");
    assert!((p.report.distortion - fit.corner).abs() < 1e-6);
    assert!(p.report.notes.iter().any(|n| n.starts_with("lens distortion corrected (estimated from the overlaps)")), "{:?}", p.report.notes);
    // Given as found, the same panorama without estimating.
    // Corrected, the panorama differs from the one stitched as through a pinhole.
    let same = |a: &Thermogram, b: &Thermogram| {
        a.width() == b.width()
            && a.height() == b.height()
            && a.celsius().iter().zip(b.celsius()).all(|(x, y)| x.to_bits() == y.to_bits() || (x.is_nan() && y.is_nan()))
    };
    assert!(!same(&p.thermogram, &plain.thermogram), "the correction changed the panorama");
    let given = run(&frames, &names, &Options { distortion: Some(fit.corner as f32), ..Options::default() }).unwrap();
    assert!(given.report.distortion_fit.is_none());
    // Given as found: the same panorama, pixel for pixel.
    assert!(same(&given.thermogram, &p.thermogram), "the same panorama as estimated");
    assert!((given.report.distortion - fit.corner).abs() < 1e-6);
    assert!(given.report.notes.iter().any(|n| n.starts_with("lens distortion corrected (as given)")));
    // Out of range: refused, naming it.
    let e = run(&frames, &names, &Options { distortion: Some(0.5), ..Options::default() }).unwrap_err().to_string();
    assert!(e.contains("distortion"), "{e}");
    // The limits themselves are taken.
    for edge in [-0.15f32, 0.15] {
        let p = run(&frames[..2], &names[..2], &Options { distortion: Some(edge), ..Options::default() }).unwrap();
        assert!((p.report.distortion - f64::from(edge)).abs() < 1e-6);
    }
    // A pinhole's frames: nothing found, near enough.
    let straight: Vec<Thermogram> = truth.iter().map(|r| scene.frame(w, h, fov, r)).collect();
    let p = run(&straight, &names, &Options { estimate_distortion: true, ..Options::default() }).unwrap();
    let fit = p.report.distortion_fit.expect("estimated");
    assert!(fit.corner.abs() < corner.abs() / 3.0, "{fit:?}");
    // Frames that agree as well whatever the distortion (one frame twice): none taken.
    let twice = vec![straight[0].clone(), straight[0].clone()];
    let p = run(&twice, &names[..2], &Options { estimate_distortion: true, ..Options::default() }).unwrap();
    let fit = p.report.distortion_fit.expect("estimated");
    if fit.score_with <= fit.score_without {
        assert_eq!(fit.corner, 0.0, "{fit:?}");
    }
}
