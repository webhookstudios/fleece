//! `hear <data folder> <base|small> <sound file>`: writes down what is said, as subtitles.
use std::sync::atomic::AtomicBool;
use std::time::Instant;

fn main() -> Result<(), String> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let ear = speech_core::hear::pick(a[0].as_ref(), &a[1]).ok_or("no model")?;
    let no = AtomicBool::new(false);
    let sound = speech_core::sound::read(a[2].as_ref(), &no)?;
    let start = Instant::now();
    let listener = speech_core::hear::Listener::load(a[0].as_ref(), ear)?;
    let loaded = start.elapsed();
    let mut all = vec![];
    listener.hear(&sound, &no, |lines, _| all.extend(lines))?;
    print!("{}", speech_core::hear::subtitles(&all));
    eprintln!("{}: {:.1} s of sound, loaded in {loaded:.1?}, all in {:.1?}", ear.id, sound.len() as f32 / 16000.0, start.elapsed());
    Ok(())
}
