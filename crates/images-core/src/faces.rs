//! Better faces. A face far from the camera is only a few dots wide, too few for the picture
//! model to draw well. So each small face is cut out, drawn again at full size, and blended
//! back. Finding them takes a tiny model (YuNet, MIT license) that runs on this computer.

use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use base64::Engine as _;
use image::imageops::{FilterType, crop_imm, fast_blur, resize};
use image::{Rgb, RgbImage};
use rten::Model;
use rten_tensor::NdTensor;
use rten_tensor::prelude::*;

use crate::engine::{Engine, Outcome, Request, Step};

/// The finder looks at a square this wide.
const LOOK: u32 = 640;
/// The size a face is drawn again at: enough for a good face, and much quicker than the 1024
/// the picture models are at home with.
const DRAW: u32 = 768;
/// Each pass: how much wider than the face the square is, and how much of it may change.
/// The first mends the face without making someone else. The second looks closer and changes
/// less, to sharpen the eyes and mouth.
const PASSES: [(f32, f32); 2] = [(1.9, 0.32), (1.4, 0.25)];
/// A crowd would take many minutes; the largest faces matter most.
const MOST: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub score: f32,
}

impl Face {
    /// How much two boxes cover the same place, 0 to 1.
    fn overlap(&self, o: &Face) -> f32 {
        let w = (self.x + self.w).min(o.x + o.w) - self.x.max(o.x);
        let h = (self.y + self.h).min(o.y + o.h) - self.y.max(o.y);
        let both = w.max(0.0) * h.max(0.0);
        both / (self.w * self.h + o.w * o.h - both).max(1.0)
    }
}

/// The faces in a picture, largest first.
pub fn find(picture: &RgbImage) -> Result<Vec<Face>, String> {
    let model = Model::load_static_slice(include_bytes!("yunet.onnx")).map_err(|e| e.to_string())?;
    let (w, h) = picture.dimensions();
    let scale = LOOK as f32 / w.max(h) as f32;
    let small = resize(picture, ((w as f32 * scale) as u32).clamp(1, LOOK), ((h as f32 * scale) as u32).clamp(1, LOOK), FilterType::Triangle);
    // Blue, green, red planes; what the picture doesn't cover stays black.
    let side = LOOK as usize;
    let mut planes = vec![0f32; 3 * side * side];
    for (x, y, p) in small.enumerate_pixels() {
        for c in 0..3 {
            planes[c * side * side + y as usize * side + x as usize] = p.0[2 - c] as f32;
        }
    }
    let input = NdTensor::from_data([1, 3, side, side], planes);
    let node = |name: String| model.node_id(&name).map_err(|e| e.to_string());
    let mut wanted = vec![];
    for stride in [8, 16, 32] {
        for part in ["cls", "obj", "bbox"] {
            wanted.push(node(format!("{part}_{stride}"))?);
        }
    }
    let out = model.run(vec![(node("input".into())?, input.view().into())], &wanted, None).map_err(|e| e.to_string())?;
    let mut values = vec![];
    for v in out {
        let t: NdTensor<f32, 3> = v.try_into().map_err(|_| "unexpected answer from the face finder".to_string())?;
        values.push(t.to_vec());
    }
    let mut found = vec![];
    for (i, stride) in [8usize, 16, 32].into_iter().enumerate() {
        let (cls, obj, boxes) = (&values[i * 3], &values[i * 3 + 1], &values[i * 3 + 2]);
        let columns = side / stride;
        for n in 0..cls.len() {
            let score = (cls[n].clamp(0.0, 1.0) * obj[n].clamp(0.0, 1.0)).sqrt();
            if score < 0.6 {
                continue;
            }
            let (b, s) = (&boxes[n * 4..n * 4 + 4], stride as f32);
            let (cx, cy) = (((n % columns) as f32 + b[0]) * s, ((n / columns) as f32 + b[1]) * s);
            let (fw, fh) = (b[2].exp() * s, b[3].exp() * s);
            found.push(Face { x: (cx - fw / 2.0) / scale, y: (cy - fh / 2.0) / scale, w: fw / scale, h: fh / scale, score });
        }
    }
    // Several boxes land on each face: keep the surest.
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Face> = vec![];
    for f in found {
        if kept.iter().all(|k| k.overlap(&f) < 0.3) {
            kept.push(f);
        }
    }
    kept.sort_by(|a, b| (b.w * b.h).total_cmp(&(a.w * a.h)));
    Ok(kept)
}

/// The square around a face that is drawn again (left, top, side), or nothing when the face
/// is already large enough to come out well, or too small to be one.
fn square(f: &Face, wider: f32, width: u32, height: u32) -> Option<(u32, u32, u32)> {
    let side = (f.w.max(f.h) * wider).round().max(96.0) as u32;
    let side = side.min(width).min(height);
    if f.w.max(f.h) < 14.0 || side as f32 > DRAW as f32 * 0.8 {
        return None;
    }
    let at = |middle: f32, room: u32| (middle - side as f32 / 2.0).round().clamp(0.0, (room - side) as f32) as u32;
    Some((at(f.x + f.w / 2.0, width), at(f.y + f.h / 2.0, height), side))
}

/// Gives a redrawn face the colors and light of the one it replaces, so it still belongs to
/// the neck and body: broad tones come from the old picture, fine detail from the new.
fn match_light(new: &mut RgbImage, old: &RgbImage) {
    let far = (new.width() as f32 * 0.07).max(2.0);
    let (was, is) = (fast_blur(old, far), fast_blur(new, far));
    for ((p, w), i) in new.pixels_mut().zip(was.pixels()).zip(is.pixels()) {
        for c in 0..3 {
            p.0[c] = (p.0[c] as f32 + w.0[c] as f32 - i.0[c] as f32).round().clamp(0.0, 255.0) as u8;
        }
    }
}

/// Puts the new face in, fading out towards the edges of its square.
fn blend(picture: &mut RgbImage, new: &RgbImage, (left, top, side): (u32, u32, u32)) {
    for (x, y, p) in new.enumerate_pixels() {
        let off = |v: u32| ((v as f32 + 0.5) / side as f32 * 2.0 - 1.0).abs();
        // Round, all new in the middle and all old at the rim.
        let far = (off(x).powi(2) + off(y).powi(2)).sqrt();
        let t = ((0.95 - far) / 0.35).clamp(0.0, 1.0);
        let t = t * t * (3.0 - 2.0 * t);
        let old = picture.get_pixel_mut(left + x, top + y);
        *old = Rgb([0, 1, 2].map(|c| (old.0[c] as f32 * (1.0 - t) + p.0[c] as f32 * t).round() as u8));
    }
}

fn png(picture: &RgbImage) -> Result<Vec<u8>, String> {
    let mut out = vec![];
    picture.write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(out)
}

/// Draws the small faces of a finished picture again. Gives nothing back when there was
/// nothing to do, or it couldn't be done: the picture is good as it is.
pub fn mend(engine: &mut Engine, made: &[u8], req: &Request, cancel: &AtomicBool, mut step: impl FnMut(usize, usize, Step)) -> Option<Vec<u8>> {
    let mut picture = image::load_from_memory(made).ok()?.to_rgb8();
    let first = picture.clone();
    let (w, h) = picture.dimensions();
    let (mut mended, mut done) = (false, 0);
    let passes = &PASSES[..(req.mend_faces as usize).min(PASSES.len())];
    'passes: for (pass, &(wider, change)) in passes.iter().enumerate() {
        // The first pass can move a face a little, so each looks for them again.
        let Ok(faces) = find(&picture) else { break };
        let squares: Vec<_> = faces.iter().filter_map(|f| square(f, wider, w, h)).take(MOST).collect();
        let all = done + squares.len() * (passes.len() - pass);
        for (n, &(left, top, side)) in squares.iter().enumerate() {
            let part = crop_imm(&picture, left, top, side, side).to_image();
            let large = resize(&part, DRAW, DRAW, FilterType::CatmullRom);
            let start = base64::engine::general_purpose::STANDARD.encode(png(&large).ok()?);
            let again = Request {
                prompt: format!("close-up of one face, clear natural eyes, {}", req.prompt),
                negative: [req.negative.as_str(), "deformed face, crossed eyes, extra faces"].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(", "),
                width: DRAW,
                height: DRAW,
                enlarge: None,
                steps: req.steps,
                guidance: req.guidance,
                seed: req.seed.wrapping_add((pass * MOST + n) as u64 + 1),
                start_from: Some((Arc::from(start), change)),
                sampler: req.sampler,
                scheduler: req.scheduler,
                only: None,
                matching: None,
                mend_faces: 0,
            };
            match engine.generate(&again, cancel, |s| step(done + n, all, s)) {
                Ok(Outcome::Made(new)) => {
                    let new = image::load_from_memory(&new).ok()?.to_rgb8();
                    let mut new = resize(&new, side, side, FilterType::Lanczos3);
                    match_light(&mut new, &crop_imm(&first, left, top, side, side).to_image());
                    blend(&mut picture, &new, (left, top, side));
                    mended = true;
                }
                _ => break 'passes,
            }
        }
        done += squares.len();
    }
    mended.then(|| png(&picture).ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_nothing_in_an_empty_picture() {
        assert_eq!(find(&RgbImage::from_pixel(900, 500, Rgb([120, 130, 140]))), Ok(vec![]));
    }

    #[test]
    fn squares_stay_inside_and_skip_large_faces() {
        let face = |x: f32, w: f32| Face { x, y: 5.0, w, h: w * 1.2, score: 1.0 };
        let (l, t, s) = square(&face(980.0, 60.0), 1.9, 1024, 1024).unwrap();
        assert!(l + s <= 1024 && t == 0 && s == 137);
        assert!(square(&face(200.0, 600.0), 1.9, 1024, 1024).is_none());
        assert!(square(&face(200.0, 5.0), 1.9, 1024, 1024).is_none());
    }

    #[test]
    fn keeps_the_skin_tone() {
        let old = RgbImage::from_pixel(80, 80, Rgb([190, 140, 110]));
        let mut new = RgbImage::from_fn(80, 80, |x, _| if x % 2 == 0 { Rgb([230, 120, 120]) } else { Rgb([210, 100, 100]) });
        match_light(&mut new, &old);
        let (a, b) = (new.get_pixel(40, 40).0, new.get_pixel(41, 40).0);
        assert!((0..3).all(|c| ((a[c] as i32 + b[c] as i32) / 2 - old.get_pixel(0, 0).0[c] as i32).abs() <= 2), "{a:?} {b:?}");
        assert!(a[0] - b[0] >= 18, "detail stays");
    }

    #[test]
    fn blends_without_a_seam() {
        let mut p = RgbImage::from_pixel(100, 100, Rgb([0; 3]));
        blend(&mut p, &RgbImage::from_pixel(50, 50, Rgb([200; 3])), (20, 20, 50));
        assert_eq!((p.get_pixel(45, 45).0[0], p.get_pixel(20, 20).0[0], p.get_pixel(20, 45).0[0]), (200, 0, 0));
    }
}
