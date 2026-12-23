//! Touching up a finished picture: drawing one painted-over spot again, and making the whole
//! picture larger. Both run on this computer, and nothing is written to disk.

use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::imageops::{FilterType, crop_imm, fast_blur, resize};
use rten::Model;
use rten_tensor::NdTensor;
use rten_tensor::prelude::*;
use image::{DynamicImage, GrayImage, Luma, Rgb, RgbImage};

use crate::engine::{Engine, Outcome, Request, Step};
use crate::model;

/// The largest picture that can be opened or made, in dots; more would fill the memory.
pub const MOST_DOTS: u64 = 48_000_000;

/// One line painted with the brush. Places and width are parts of the picture's width.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stroke {
    pub points: Vec<(f32, f32)>,
    pub width: f32,
}

/// The painted spot as a picture: white where it was painted.
pub fn mask(strokes: &[Stroke], width: u32, height: u32) -> GrayImage {
    let mut out = GrayImage::new(width, height);
    let size = width as f32;
    for s in strokes {
        let r = (s.width * size / 2.0).max(1.0);
        let mut dot = |x: f32, y: f32| {
            let from = |v: f32| (v - r).floor().max(0.0) as u32;
            let to = |v: f32, room: u32| ((v + r).ceil().max(0.0) as u32).min(room);
            for py in from(y)..to(y, height) {
                for px in from(x)..to(x, width) {
                    if (px as f32 + 0.5 - x).powi(2) + (py as f32 + 0.5 - y).powi(2) <= r * r {
                        out.put_pixel(px, py, Luma([255]));
                    }
                }
            }
        };
        let points: Vec<(f32, f32)> = s.points.iter().map(|(x, y)| (x * size, y * size)).collect();
        if let [(x, y)] = points[..] {
            dot(x, y);
        }
        for pair in points.windows(2) {
            let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
            let steps = ((bx - ax).hypot(by - ay) / (r / 3.0).max(1.0)).ceil().max(1.0);
            for i in 0..=steps as u32 {
                let t = i as f32 / steps;
                dot(ax + (bx - ax) * t, ay + (by - ay) * t);
            }
        }
    }
    out
}

/// What is cut out and drawn again: left, top, width, height.
type Area = (u32, u32, u32, u32);

/// The painted spot with enough around it for the model to see what it belongs to.
fn area(mask: &GrayImage, least: u32) -> Option<Area> {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for (x, y, p) in mask.enumerate_pixels() {
        if p.0[0] > 0 {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
        }
    }
    if x1 == 0 {
        return None;
    }
    let (w, h) = mask.dimensions();
    let (bw, bh) = (x1 - x0, y1 - y0);
    // Square where there is room, and never so tight that the model sees nothing else.
    let side = ((bw.max(bh) as f32 * 1.8) as u32).max(least);
    let (aw, ah) = (side.min(w), side.min(h));
    let at = |from: u32, size: u32, part: u32, room: u32| (from + size / 2).saturating_sub(part / 2).min(room - part);
    Some((at(x0, bw, aw, w), at(y0, bh, ah, h), aw, ah))
}

/// The size an area is drawn at: about what the models are at home with, in its proportions.
fn drawn(w: u32, h: u32) -> (u32, u32) {
    let scale = (1024.0 * 1024.0 / (w as f32 * h as f32)).sqrt();
    let by = |v: u32| ((v as f32 * scale / 64.0).round() as u32).clamp(8, 32) * 64;
    (by(w), by(h))
}

fn png(picture: &DynamicImage) -> Result<Vec<u8>, String> {
    let mut out = vec![];
    picture.write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(out)
}

fn base64_png(picture: DynamicImage) -> Result<Arc<str>, String> {
    Ok(STANDARD.encode(png(&picture)?).into())
}

/// Paints the spot over with the colors around it, so something new isn't tinted by what was
/// there before. Works small: only broad colors are wanted.
fn cover(part: &RgbImage, spot: &GrayImage) -> RgbImage {
    const SMALL: u32 = 96;
    let (w, h) = part.dimensions();
    let small = resize(part, SMALL, SMALL, FilterType::Triangle);
    let hole = resize(spot, SMALL, SMALL, FilterType::Triangle);
    let known = |x: u32, y: u32| hole.get_pixel(x, y).0[0] < 8;
    let near: Vec<(f32, f32, [u8; 3])> =
        small.enumerate_pixels().filter(|(x, y, _)| known(*x, *y)).map(|(x, y, p)| (x as f32, y as f32, p.0)).collect();
    if near.is_empty() {
        return part.clone();
    }
    // Each hidden dot is an average of the ones that show, the nearest counting most.
    let filled = RgbImage::from_fn(SMALL, SMALL, |x, y| {
        if known(x, y) {
            return *small.get_pixel(x, y);
        }
        let (mut sum, mut all) = ([0f32; 3], 0f32);
        for (nx, ny, c) in &near {
            let weight = 1.0 / ((nx - x as f32).powi(2) + (ny - y as f32).powi(2)).powi(2);
            all += weight;
            for i in 0..3 {
                sum[i] += c[i] as f32 * weight;
            }
        }
        Rgb(sum.map(|v| (v / all).round() as u8))
    });
    let filled = resize(&filled, w, h, FilterType::CatmullRom);
    RgbImage::from_fn(w, h, |x, y| *if spot.get_pixel(x, y).0[0] > 0 { &filled } else { part }.get_pixel(x, y))
}

/// Puts the new drawing in where the spot was painted, fading at its edge. Every dot away
/// from the spot stays exactly as it was.
fn blend(picture: &mut RgbImage, new: &RgbImage, mask: &GrayImage, (left, top, w, h): Area) {
    let part = crop_imm(mask, left, top, w, h).to_image();
    let soft = fast_blur(&part, (w.max(h) as f32 / 90.0).clamp(1.5, 24.0));
    for (x, y, p) in new.enumerate_pixels() {
        // The painted spot is all new; the fade is outside it.
        let t = if part.get_pixel(x, y).0[0] > 0 { 1.0 } else { (soft.get_pixel(x, y).0[0] as f32 / 128.0).min(1.0) };
        if t <= 0.0 {
            continue;
        }
        let old = picture.get_pixel_mut(left + x, top + y);
        *old = Rgb([0, 1, 2].map(|c| (old.0[c] as f32 * (1.0 - t) + p.0[c] as f32 * t).round() as u8));
    }
}

/// Draws the painted spot again. `req` holds the words, the steps and the seed; its size is
/// worked out here. `change` is how far the new drawing may go from the old, 0 to 1.
pub fn fix(engine: &mut Engine, made: &[u8], strokes: &[Stroke], req: &Request, change: f32, cancel: &AtomicBool, step: impl FnMut(Step)) -> Result<Outcome, String> {
    let mut picture = image::load_from_memory(made).map_err(|e| e.to_string())?.to_rgb8();
    let mask = mask(strokes, picture.width(), picture.height());
    let place @ (left, top, w, h) = area(&mask, 384).ok_or("Paint over the part to fix first.")?;
    let (dw, dh) = drawn(w, h);
    let part = resize(&crop_imm(&picture, left, top, w, h).to_image(), dw, dh, FilterType::CatmullRom);
    let spot = crop_imm(&mask, left, top, w, h).to_image();
    // A little wider than painted, so the fade has something new under it.
    let spot = fast_blur(&resize(&spot, dw, dh, FilterType::Triangle), 14.0);
    let spot = GrayImage::from_fn(dw, dh, |x, y| Luma([if spot.get_pixel(x, y).0[0] > 12 { 255 } else { 0 }]));
    let part = if change > 0.7 { cover(&part, &spot) } else { part };
    let again = Request {
        width: dw,
        height: dh,
        enlarge: None,
        start_from: Some((base64_png(part.into())?, change)),
        only: Some(base64_png(spot.into())?),
        matching: None,
        mend_faces: 0,
        prompt: req.prompt.clone(),
        negative: req.negative.clone(),
        ..*req
    };
    match engine.generate(&again, cancel, step)? {
        Outcome::Made(new) => {
            let new = image::load_from_memory(&new).map_err(|e| e.to_string())?.to_rgb8();
            let filter = if w < dw { FilterType::Lanczos3 } else { FilterType::CatmullRom };
            blend(&mut picture, &resize(&new, w, h, filter), &mask, place);
            Ok(Outcome::Made(png(&picture.into())?))
        }
        other => Ok(other),
    }
}

/// The size the removing model works at.
const REMOVE: u32 = 512;

/// Takes away what was painted over and carries on what is around it. Uses a small model of its
/// own (LaMa) that runs on the processor, so the image engine isn't needed.
pub fn remove(data: &Path, made: &[u8], strokes: &[Stroke]) -> Result<Vec<u8>, String> {
    let mut picture = image::load_from_memory(made).map_err(|e| e.to_string())?.to_rgb8();
    let mask = mask(strokes, picture.width(), picture.height());
    let place @ (left, top, w, h) = area(&mask, REMOVE).ok_or("Paint over the part to fix first.")?;
    let part = resize(&crop_imm(&picture, left, top, w, h).to_image(), REMOVE, REMOVE, FilterType::CatmullRom);
    let spot = resize(&crop_imm(&mask, left, top, w, h).to_image(), REMOVE, REMOVE, FilterType::Triangle);
    // A little wider than painted: a thin rim left over would be carried on.
    let spot = fast_blur(&spot, 6.0);
    let n = REMOVE as usize;
    let (mut colors, mut hole) = (vec![0f32; 3 * n * n], vec![0f32; n * n]);
    for (i, (p, s)) in part.pixels().zip(spot.pixels()).enumerate() {
        for c in 0..3 {
            colors[c * n * n + i] = p.0[c] as f32 / 255.0;
        }
        hole[i] = (s.0[0] > 12) as u8 as f32;
    }
    let e = |e: &dyn std::fmt::Display| format!("The removing model couldn't run: {e}");
    let model = Model::load_file(model::folder(data).join(model::REMOVER_FILE)).map_err(|x| e(&x))?;
    let (colors, hole) = (NdTensor::from_data([1, 3, n, n], colors), NdTensor::from_data([1, 1, n, n], hole));
    let node = |name: &str| model.node_id(name).map_err(|x| e(&x));
    let out = model.run_n(vec![(node("image")?, colors.view().into()), (node("mask")?, hole.view().into())], [node("output")?], None).map_err(|x| e(&x))?;
    let [out] = out;
    let out: NdTensor<f32, 4> = out.try_into().map_err(|_| e(&"unexpected answer"))?;
    let out = out.to_vec();
    if out.len() != 3 * n * n {
        return Err(e(&"unexpected size"));
    }
    let new = RgbImage::from_fn(REMOVE, REMOVE, |x, y| Rgb([0, 1, 2].map(|c| out[c * n * n + (y * REMOVE + x) as usize].round().clamp(0.0, 255.0) as u8)));
    blend(&mut picture, &resize(&new, w, h, FilterType::CatmullRom), &mask, place);
    png(&picture.into())
}

/// The enlarging model always makes a picture four times as wide and high.
const TIMES: u32 = 4;
/// It works through the picture in squares this wide, each with some of its neighbours so
/// the joins don't show.
const TILE: u32 = 384;
const SHARED: u32 = 24;

/// Where each square starts and how long it is, along one side.
fn tiles(length: u32) -> Vec<(u32, u32)> {
    (0..length).step_by(TILE as usize).map(|at| (at, TILE.min(length - at))).collect()
}

/// How much larger a picture may be made: two or four times, or nothing.
pub fn room(width: u32, height: u32, times: u32) -> bool {
    width as u64 * height as u64 * (times as u64).pow(2) <= MOST_DOTS
}

/// Makes a picture `times` as wide and high, with clean edges and detail.
pub fn enlarge(engine: &mut Engine, made: &[u8], times: u32, cancel: &AtomicBool, mut step: impl FnMut(Step)) -> Result<Outcome, String> {
    let picture = image::load_from_memory(made).map_err(|e| e.to_string())?.to_rgb8();
    let (w, h) = picture.dimensions();
    if !room(w, h, times) {
        return Err("That would be too large a picture.".into());
    }
    let mut out = RgbImage::new(w * times, h * times);
    let squares: Vec<_> = tiles(h).into_iter().flat_map(|y| tiles(w).into_iter().map(move |x| (x, y))).collect();
    for (n, &((x, tw), (y, th))) in squares.iter().enumerate() {
        step(Step { stage: "enlarging".into(), done: n as u64, total: squares.len() as u64 });
        let (left, top) = (x.saturating_sub(SHARED), y.saturating_sub(SHARED));
        let (right, bottom) = ((x + tw + SHARED).min(w), (y + th + SHARED).min(h));
        let part = crop_imm(&picture, left, top, right - left, bottom - top).to_image();
        let large = match engine.upscale(model::ENLARGER, &base64_png(part.into())?, cancel)? {
            Outcome::Made(png) => image::load_from_memory(&png).map_err(|e| e.to_string())?.to_rgb8(),
            other => return Ok(other),
        };
        if large.dimensions() != ((right - left) * TIMES, (bottom - top) * TIMES) {
            return Err("The enlarging model gave back an unexpected size.".into());
        }
        let inner = crop_imm(&large, (x - left) * TIMES, (y - top) * TIMES, tw * TIMES, th * TIMES).to_image();
        let inner = if times == TIMES { inner } else { resize(&inner, tw * times, th * times, FilterType::Lanczos3) };
        image::imageops::replace(&mut out, &inner, (x * times) as i64, (y * times) as i64);
        if cancel.load(Ordering::Relaxed) {
            return Ok(Outcome::Cancelled);
        }
    }
    Ok(Outcome::Made(png(&out.into())?))
}

/// A picture of the user's own, turned upright, as a PNG without any notes in it.
pub fn open(path: &Path) -> Result<(Vec<u8>, u32, u32), String> {
    use image::ImageDecoder as _;
    let err = |e: image::ImageError| format!("Couldn't open that picture: {e}");
    let reader = image::ImageReader::open(path).and_then(|r| r.with_guessed_format()).map_err(|e| format!("Couldn't open that picture: {e}"))?;
    let mut decoder = reader.into_decoder().map_err(err)?;
    let (w, h) = decoder.dimensions();
    if w as u64 * h as u64 > MOST_DOTS {
        return Err("That picture is too large to work on here.".into());
    }
    let turn = decoder.orientation().map_err(err)?;
    let mut picture = DynamicImage::from_decoder(decoder).map_err(err)?;
    picture.apply_orientation(turn);
    // See-through parts turn white; the models only know solid pictures.
    let solid = picture.to_rgba8();
    let solid = RgbImage::from_fn(solid.width(), solid.height(), |x, y| {
        let [r, g, b, a] = solid.get_pixel(x, y).0;
        Rgb([r, g, b].map(|c| ((c as u32 * a as u32 + 255 * (255 - a as u32)) / 255) as u8))
    });
    let (w, h) = solid.dimensions();
    Ok((png(&solid.into())?, w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dab(x: f32, y: f32, width: f32) -> Vec<Stroke> {
        vec![Stroke { points: vec![(x, y), (x + 0.02, y)], width }]
    }

    #[test]
    fn only_the_painted_spot_changes() {
        let mut p = RgbImage::from_pixel(1000, 600, Rgb([10, 20, 30]));
        let m = mask(&dab(0.5, 0.3, 0.1), 1000, 600);
        let place @ (l, t, w, h) = area(&m, 384).unwrap();
        assert!(w >= 384 && h >= 384 && l + w <= 1000 && t + h <= 600);
        blend(&mut p, &RgbImage::from_pixel(w, h, Rgb([200; 3])), &m, place);
        assert_eq!(p.get_pixel(500, 300).0, [200; 3], "painted");
        assert_eq!(p.get_pixel(l + 2, t + 2).0, [10, 20, 30], "beside it");
        assert_eq!(p.get_pixel(0, 0).0, [10, 20, 30]);
    }

    #[test]
    fn spots_at_the_edge_stay_inside() {
        for (x, y) in [(0.0, 0.0), (0.98, 0.0), (0.0, 0.55), (0.98, 0.55)] {
            let (l, t, w, h) = area(&mask(&dab(x, y, 0.08), 900, 500), 384).unwrap();
            assert!(l + w <= 900 && t + h <= 500);
        }
        assert_eq!(area(&mask(&[], 100, 100), 384), None);
        assert_eq!(area(&mask(&dab(3.0, 3.0, 0.1), 100, 100), 384), None, "off the picture");
    }

    #[test]
    fn covers_with_the_colors_around() {
        let part = RgbImage::from_fn(200, 200, |x, y| if (60..140).contains(&x) && (60..140).contains(&y) { Rgb([255; 3]) } else { Rgb([90, 50, 20]) });
        let spot = GrayImage::from_fn(200, 200, |x, y| Luma([if (50..150).contains(&x) && (50..150).contains(&y) { 255 } else { 0 }]));
        let c = cover(&part, &spot).get_pixel(100, 100).0;
        assert!((0..3).all(|i| c[i].abs_diff([90, 50, 20][i]) < 4), "{c:?}");
    }

    #[test]
    fn sizes_suit_the_engine() {
        for (w, h) in [(384, 384), (1920, 400), (300, 2000), (1024, 1024)] {
            let (a, b) = drawn(w, h);
            assert!(a % 64 == 0 && b % 64 == 0 && (400_000..1_500_000).contains(&(a * b)), "{a}x{b}");
        }
        assert_eq!(tiles(800), [(0, 384), (384, 384), (768, 32)]);
        assert!(room(2048, 2048, 2) && !room(2048, 2048, 4));
    }
}
