//! The Policies window: privacy, terms, disclosures and credits, readable offline. Opened from
//! the small "Policies" link at the bottom of the sidebar.

use egui::{RichText, Ui, Vec2};
use sedge_kit as kit;

pub const UPDATED: &str = "December 23, 2026";
const SITE: &str = "https://webhookstudioapps.netlify.app";

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Tab {
    #[default]
    Privacy,
    Terms,
    Credits,
}

/// A block of policy text: a heading, then paragraphs. Lines starting with "• " are bullets.
struct Section {
    heading: &'static str,
    body: &'static [&'static str],
}

const PRIVACY: &[Section] = &[
    Section {
        heading: "The short version",
        body: &["Fleece has no accounts, no ads, no analytics and no tracking. Your chats, code, files, pictures and speech stay on your computer. Nothing is sent to webhookstudios, whether Fleece is online or in Offline mode."],
    },
    Section {
        heading: "What Fleece keeps on your computer",
        body: &[
            "• Your chats, one file each, in Fleece's data folder (chats). The words of documents you add are saved with the chat. Pictures never are: only their names, and Fleece forgets the rest when it closes.",
            "• If you point a chat at a folder, its documents are read into memory while the chat is open. The chat keeps where the folder is and the names of the files each answer used. The files are never changed or copied.",
            "• Your settings, saved instructions, recent projects and Run settings (config.json in Fleece's settings folder).",
            "• Files you save in Code mode, where you choose to save them.",
            "• In Images: the models and image engine you download, and your settings. Descriptions and pictures are kept only while Fleece is open, unless you save a picture. That goes for pictures you open to fix or enlarge too; your own file is never changed.",
            "• In Speech: the voices and listening models you download, and which ones you picked. Text and speech are kept only while Fleece is open, unless you save them.",
            "• The microphone is on only after you press its button, until you finish or cancel. Recordings are written down on this computer and never saved or sent.",
            "• In Code, your recent projects and choices for them. While Fleece is open, also copies of a project's files, so the agent's work can be undone. They are deleted when it closes.",
            "• In Settings, turn off Keep chats to delete all chats every time Fleece closes, or Keep Code history to forget recent projects.",
            "You can delete any of these at any time. Removing Fleece does not delete them on its own.",
        ],
    },
    Section {
        heading: "Who Fleece talks to, and why",
        body: &[
            "• Ollama, at the address in Settings (on this computer by default, 127.0.0.1:11434). Your messages, the files and pictures you add in Chat, the parts of a folder that fit your question, and the project files used in Code go to Ollama so a model can answer. Models that run on Ollama's own servers are left out. If you change the address to another computer, they go there instead.",
            "• When you download a model, Ollama fetches it from its own model library, or from Hugging Face if you found it there. Fleece only asks Ollama to do it.",
            "• Hugging Face (huggingface.co), only when you search it or open a model's sizes in Get models. It receives the words you searched for and, as any website does, your internet address. Your chats and files are never sent.",
            "• GitHub (github.com), only when you press Check for updates, to see the newest version of Ollama, and ollama.com when you update Ollama from Fleece. Fleece runs Ollama's own installer and never updates it without asking.",
            "• The live preview in Code mode is served on 127.0.0.1 only, so other computers can't see it. It opens in your own web browser.",
            "• In Images, only when you download: GitHub for the image engine and the enlarging add-on, and Hugging Face for the models and the removing add-on. Descriptions and pictures are made on this computer and never sent.",
            "• In Speech, only when you download the voices or a listening model: Hugging Face.",
            "• Links you click in an answer open in your web browser.",
            "Fleece itself sends nothing anywhere else.",
        ],
    },
    Section {
        heading: "Offline mode",
        body: &[
            "Offline mode blocks every internet connection Fleece makes, downloads too. Chat, Code, Images and Speech keep working with what is already on your computer.",
            "It covers Fleece itself. Ollama is a separate program that may connect on its own, for example to look for updates, and programs you run in Code can use the internet. In Offline mode the agent asks before every command. Links still open in your web browser.",
        ],
    },
    Section {
        heading: "Running code",
        body: &["Run and the output panel start programs on your computer with your permissions, the same as typing the command yourself. Read changes the assistant suggests before you apply or run them. The agent does the same work by itself, and asks first as often as you choose. With Hands-free it doesn't ask."],
    },
    Section {
        heading: "Children",
        body: &["Fleece is not directed at children under 13 and does not knowingly collect information from anyone. Answers come from the models you choose to download, which we don't make or review."],
    },
    Section {
        heading: "Changes",
        body: &["If this changes, the date at the top changes too, and the update ships with a new version of Fleece."],
    },
];

const TERMS: &[Section] = &[
    Section {
        heading: "Free software",
        body: &["Fleece is free software released under the GNU General Public License, version 2 or later (GPL-2.0-or-later). You may use, study, share and change it under that license. Its source code is on GitHub."],
    },
    Section {
        heading: "No warranty",
        body: &["As the license says, Fleece is provided “as is”, without warranty of any kind, express or implied, including fitness for a particular purpose. To the extent the law allows, webhookstudios is not liable for any loss or damage from using it, including from code or changes a model suggests."],
    },
    Section {
        heading: "Answers can be wrong",
        body: &["AI models make mistakes, sometimes confidently. Check what they say before relying on it, and don't use them for medical, legal, financial or safety decisions. Each model has its own license and terms from its makers, which apply when you download and use it."],
    },
    Section {
        heading: "What you make",
        body: &["webhookstudios claims no rights in what you make with Fleece. You are responsible for how you use it, including having the right to use the words, files and pictures you put in, and not passing off made speech or pictures as a real person's. A model's license can add limits of its own."],
    },
    Section {
        heading: "Ollama",
        body: &["Fleece needs Ollama, a separate program that you install yourself. It is not part of Fleece and has its own license and terms. webhookstudios is an independent project and is not affiliated with or endorsed by Ollama or the makers of any model."],
    },
];

const CREDITS: &[Section] = &[
    Section {
        heading: "Fleece",
        body: &["© webhookstudios. Licensed under GPL-2.0-or-later."],
    },
    Section {
        heading: "Fonts and icons",
        body: &[
            "• Young Serif, by Bastien Sozeau, under the SIL Open Font License 1.1.",
            "• Public Sans, by the U.S. Web Design System, under the SIL Open Font License 1.1.",
            "• Phosphor Icons, under the MIT License.",
        ],
    },
    Section {
        heading: "Images",
        body: &[
            "• stable-diffusion.cpp by leejet and others (MIT): the image engine, downloaded when you set Images up.",
            "• The image models are downloaded from their authors on Hugging Face, each under its own license, shown in Images settings.",
            "• Real-ESRGAN, © 2021 Xintao Wang (BSD-3-Clause): makes pictures larger, if you download it.",
            "• LaMa, by Samsung Research (Apache-2.0), in the ONNX version by Carve: takes things out of pictures, if you download it.",
        ],
    },
    Section {
        heading: "Finding faces",
        body: &["• YuNet, © 2020 Shiqi Yu (MIT): finds the faces Images draws again."],
    },
    Section {
        heading: "Speech",
        body: &[
            "• Kokoro-82M, by hexgrad (Apache-2.0): the voices, in the ONNX version by the onnx-community.",
            "• Kokoro was trained in part on recordings shared under Creative Commons Attribution: Koniwa (CC BY 3.0) and the SIWIS French Speech Synthesis Database (CC BY 4.0).",
            "• Misaki by hexgrad (Apache-2.0) and misaki-rs (MIT): how words are said.",
            "• The CMU Pronouncing Dictionary, © 1993-2015 Carnegie Mellon University. All rights reserved. Used under its BSD-style license; its text ships with Fleece's source code. It is provided “as is”, without any warranty.",
            "• Whisper, by OpenAI (Apache-2.0), in the ONNX version by the onnx-community: writes down speech, if you download it.",
            "• RTen (MIT or Apache-2.0): running the voices, the listening models, the face finder and LaMa.",
            "• Symphonia (MPL-2.0): reading sound and video files.",
            "• rodio and cpal (MIT or Apache-2.0): playing sound and the microphone. shine-rs (LGPL-2.0): making MP3 files.",
        ],
    },
    Section {
        heading: "Open-source libraries",
        body: &[
            "Fleece is built with these projects, among others. Thank you to everyone who works on them.",
            "• egui, eframe and egui_extras (MIT or Apache-2.0): the interface.",
            "• syntect (MIT): code highlighting, with its bundled language definitions.",
            "• pulldown-cmark (MIT): reading formatted answers.",
            "• similar (Apache-2.0): showing changes.",
            "• ureq (MIT or Apache-2.0), rustls (Apache-2.0, ISC or MIT): connections.",
            "• rfd (MIT): the system's file and folder pickers.",
            "• pdf-extract (MIT) and zip (MIT): reading files you add to a chat, and saving chats as Word documents.",
            "• trash (MIT): moving files to the trash.",
            "• regex, serde, chrono, open, dirs and sysinfo (MIT or Apache-2.0).",
            "The full license texts ship with Fleece's source code.",
        ],
    },
];

fn section(ui: &mut Ui, s: &Section) {
    let p = kit::palette(ui.ctx());
    ui.add_space(10.0);
    ui.label(kit::display(s.heading, 16.5));
    ui.add_space(2.0);
    for para in s.body {
        if let Some(b) = para.strip_prefix("• ") {
            ui.horizontal_top(|ui| {
                ui.label(RichText::new("•").color(p.muted));
                ui.add(egui::Label::new(b).wrap());
            });
        } else {
            ui.add(egui::Label::new(*para).wrap());
            ui.add_space(2.0);
        }
    }
}

/// The window body. Returns a web address to open, if a link was clicked.
pub fn show(ui: &mut Ui, tab: &mut Tab) -> Option<String> {
    let p = kit::palette(ui.ctx());
    let mut open = None;
    ui.set_width(520.0);
    ui.horizontal(|ui| {
        for (t, label) in [(Tab::Privacy, "Privacy"), (Tab::Terms, "Terms"), (Tab::Credits, "Credits")] {
            if ui.add(egui::Button::new(label).selected(*tab == t).min_size(Vec2::new(90.0, 30.0))).clicked() {
                *tab = t;
            }
        }
    });
    ui.add_space(4.0);
    ui.label(RichText::new(format!("Last updated {UPDATED}")).size(12.5).color(p.muted));
    egui::ScrollArea::vertical().max_height((ui.ctx().content_rect().height() - 240.0).clamp(160.0, 420.0)).auto_shrink([false, true]).show(ui, |ui| {
        let list = match tab {
            Tab::Privacy => PRIVACY,
            Tab::Terms => TERMS,
            Tab::Credits => CREDITS,
        };
        for s in list {
            section(ui, s);
        }
        ui.add_space(8.0);
    });
    ui.separator();
    ui.horizontal(|ui| {
        ui.label(RichText::new("The website's policies:").size(13.0).color(p.muted));
        if ui.link(RichText::new("Privacy").size(13.0)).clicked() {
            open = Some(format!("{SITE}/privacy.html"));
        }
        if ui.link(RichText::new("Terms").size(13.0)).clicked() {
            open = Some(format!("{SITE}/terms.html"));
        }
        if ui.link(RichText::new("Accessibility").size(13.0)).clicked() {
            open = Some(format!("{SITE}/accessibility.html"));
        }
    });
    open
}
