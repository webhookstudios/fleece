//! Tries the agent without a window: agent <model> <folder> <context> <request>
//! It never asks, so only point it at a folder made for testing.

use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8};
use std::time::Instant;

use fleece_core::agent::{Action, Event, Permission, Setup, run};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [model, folder, context, request] = args.as_slice() else { return eprintln!("agent <model> <folder> <context> <request>") };
    let client = fleece_core::Client::new("");
    let thinking = client.capabilities(model).iter().any(|c| c == "thinking");
    let setup = Setup {
        client,
        model: model.clone(),
        project: folder.into(),
        num_ctx: context.parse().unwrap_or(16384),
        thinking,
        permission: Arc::new(AtomicU8::new(Permission::HandsFree as u8)),
        cancel: Arc::new(AtomicBool::new(false)),
    };
    let (_keep, answers) = std::sync::mpsc::channel();
    let (begun, steps) = (Instant::now(), Cell::new(0));
    let send = |e: Event| match e {
        Event::Step { action, .. } => {
            steps.set(steps.get() + 1);
            let what = match action {
                Action::Look(t) => t,
                Action::Write { path, before, after } => format!("write {path} ({} -> {} lines)", before.lines().count(), after.lines().count()),
                Action::Delete(p) => format!("delete {p}"),
                Action::Run(c) => format!("$ {c}"),
            };
            println!("[{:>4}s] {what}", begun.elapsed().as_secs());
        }
        Event::StepDone { ok, result, .. } => println!("        {} {}", if ok { "ok" } else { "NO" }, result.chars().take(220).collect::<String>().replace('\n', " | ")),
        Event::Text(t) => print!("{t}"),
        _ => {}
    };
    let mut messages = vec![];
    let end = run(&setup, &mut messages, request, &send, &answers);
    println!("\n== {end:?}, {} steps, {} s", steps.get(), begun.elapsed().as_secs());
}
