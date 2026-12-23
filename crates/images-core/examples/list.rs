//! Writes a list of pictures with a model Ollama has: list <model> <count> <request>
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let r = images_core::batch::write(&a[0], &a[2], a[1].parse().unwrap(), vec![], |items| {
        items.iter().for_each(|i| println!("- {}: {}", i.title, i.prompt));
        true
    });
    println!("{r:?}");
}
