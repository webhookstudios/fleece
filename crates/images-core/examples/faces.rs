//! faces <picture>...: lists the faces found.
//! faces make <data folder> <out folder> <seed> <prompt>: a picture before and after mending.
//! A before-<seed>.png that is there already is used again.
use images_core::{engine::*, faces, model};
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a[0] != "make" {
        for p in &a {
            let t = std::time::Instant::now();
            let f = faces::find(&image::open(p).unwrap().to_rgb8()).unwrap();
            println!("{p}: {} faces, {:?}, {:?}", f.len(), t.elapsed(), f.iter().map(|f| (f.x as i32, f.y as i32, f.w as i32, f.h as i32, f.score)).collect::<Vec<_>>());
        }
        return;
    }
    let data = std::path::PathBuf::from(&a[1]);
    let pack = model::current(&data, "realvis").unwrap();
    let how = pack.image.as_ref().unwrap();
    let path = model::find(&data, "", pack.id).unwrap();
    let stop = Default::default();
    let mut e = Engine::start(&find(&data).unwrap(), &data, &path, false, &stop).unwrap();
    let req = Request { prompt: a[4].clone(), negative: String::new(), width: 1024, height: 1024, enlarge: None, steps: how.steps[1], guidance: how.guidance.unwrap_or(5.0), seed: a[3].parse().unwrap(), start_from: None, only: None, sampler: how.sampler, scheduler: how.scheduler, matching: None, mend_faces: std::env::var("PASSES").map_or(1, |p| p.parse().unwrap()) };
    let t = std::time::Instant::now();
    let before = format!("{}/before-{}.png", a[2], a[3]);
    let png = std::fs::read(&before).unwrap_or_else(|_| {
        let Outcome::Made(png) = e.generate(&req, &stop, |_| {}).unwrap() else { panic!("not made") };
        png
    });
    println!("made in {:?}", t.elapsed());
    std::fs::write(&before, &png).unwrap();
    let t = std::time::Instant::now();
    let new = faces::mend(&mut e, &png, &req, &stop, |_, _, _| {});
    println!("mended {} in {:?}", new.is_some(), t.elapsed());
    if let Some(new) = new { std::fs::write(format!("{}/after-{}.png", a[2], a[3]), new).unwrap(); }
}
