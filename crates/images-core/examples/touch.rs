//! touch make <data folder> <picture out> <seed> <words>
//! touch fix <data folder> <picture> <out> <x;x…> <y;y…> <width> <change> <words>: draws one spot again.
//! touch remove <data folder> <picture> <out> <x;x…> <y;y…> <width>: takes away what is there.
//! touch enlarge <data folder> <picture> <out> <times>
use images_core::{engine::*, model, touch};

fn spot(a: &[String]) -> touch::Stroke {
    let list = |s: &str| s.split(';').map(|p| p.parse::<f32>().unwrap()).collect::<Vec<_>>();
    touch::Stroke { points: list(&a[4]).into_iter().zip(list(&a[5])).collect(), width: a[6].parse().unwrap() }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let n = |i: usize| a[i].parse::<f32>().unwrap();
    let data = std::path::PathBuf::from(&a[1]);
    if a[0] == "remove" {
        let t = std::time::Instant::now();
        std::fs::write(&a[3], touch::remove(&data, &std::fs::read(&a[2]).unwrap(), &[spot(&a)]).unwrap()).unwrap();
        println!("removed in {:?}", t.elapsed());
        return;
    }
    let pack = model::current(&data, "realvis").unwrap();
    let how = pack.image.as_ref().unwrap();
    let path = model::find(&data, "", pack.id).unwrap();
    let stop = Default::default();
    let mut e = Engine::start(&find(&data).unwrap(), &data, &path, false, &stop).unwrap();
    let words = a.last().unwrap().clone();
    let req = Request { prompt: words, negative: String::new(), width: 1024, height: 1024, enlarge: None, steps: how.steps[1], guidance: how.guidance.unwrap_or(5.0), seed: 7, start_from: None, only: None, sampler: how.sampler, scheduler: how.scheduler, matching: None, mend_faces: 0 };
    let t = std::time::Instant::now();
    let (out, made) = match a[0].as_str() {
        "make" => (&a[2], e.generate(&Request { seed: a[3].parse().unwrap(), ..req }, &stop, |_| {})),
        "fix" => {
            (&a[3], touch::fix(&mut e, &std::fs::read(&a[2]).unwrap(), &[spot(&a)], &req, n(7), &stop, |_| {}))
        }
        _ => (&a[3], touch::enlarge(&mut e, &std::fs::read(&a[2]).unwrap(), a[4].parse().unwrap(), &stop, |s| eprintln!("{} of {}", s.done, s.total))),
    };
    match made.unwrap() {
        Outcome::Made(png) => std::fs::write(out, png).unwrap(),
        Outcome::Cancelled => println!("stopped"),
        Outcome::Crowded => println!("crowded"),
    }
    println!("{} in {:?}", a[0], t.elapsed());
}
