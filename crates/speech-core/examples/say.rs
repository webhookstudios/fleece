//! Speaks without a window: say <data folder> <voice> <speed> <out.wav|out.mp3> <text>
use speech_core::{save, speak::Speaker, voices};
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let data = std::path::PathBuf::from(&a[0]);
    if !voices::installed(&data) {
        println!("download: {:?}", voices::download(&data, &Default::default()));
    }
    let mut s = Speaker::load(&data).unwrap();
    let v = voices::find(&a[1]);
    println!("{}", s.sounds(&a[4], v.british).unwrap());
    let (start, mut all, mut first) = (std::time::Instant::now(), vec![], None);
    let r = s.say(&a[4], v, a[2].parse().unwrap(), &Default::default(), |x, _| {
        first.get_or_insert(start.elapsed());
        all.extend(x);
    });
    println!("{r:?}: {:.1} s of speech in {:.1?}, first sound after {:.1?}", all.len() as f32 / 24000.0, start.elapsed(), first);
    std::fs::write(&a[3], if a[3].ends_with("mp3") { save::mp3(&all).unwrap() } else { save::wav(&all) }).unwrap();
}
