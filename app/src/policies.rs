//! The Policies window: privacy, terms, disclosures and credits, readable offline. Opened from
//! the small "Policies" link at the bottom of the sidebar.

use egui::{RichText, Ui, Vec2};
use sedge_kit as kit;

pub const UPDATED: &str = "December 22, 2026";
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
        body: &["Fleece has no accounts, no ads, no analytics and no tracking. Your chats, your code and your questions stay on your computer. Nothing is sent to webhookstudios."],
    },
    Section {
        heading: "What Fleece keeps on your computer",
        body: &[
            "• Your chats, one file each, in Fleece's data folder (chats).",
            "• Your settings, recent projects and Run settings (config.json in Fleece's settings folder).",
            "• Files you save in Code mode, where you choose to save them.",
            "• In Images: the models and image engine you download, and your settings. Descriptions and pictures are kept only while Fleece is open, unless you save a picture.",
            "You can delete any of these at any time. Removing Fleece does not delete them on its own.",
        ],
    },
    Section {
        heading: "Who Fleece talks to, and why",
        body: &[
            "• Ollama, at the address in Settings (on this computer by default, 127.0.0.1:11434). Your messages, and in Code mode the open file or the lines you selected, go to Ollama so a model can answer. If you change the address to another computer, they go there instead.",
            "• When you download a model, Ollama fetches it from its own model library, or from Hugging Face if you found it there. Fleece only asks Ollama to do it.",
            "• Hugging Face (huggingface.co), only when you search it or open a model's sizes in Get models. It receives the words you searched for and, as any website does, your internet address. Your chats and files are never sent.",
            "• GitHub (github.com), only when you press Check for updates, to see the newest version of Ollama, and ollama.com when you update Ollama from Fleece. Fleece runs Ollama's own installer and never updates it without asking.",
            "• The live preview in Code mode is served on 127.0.0.1 only, so other computers can't see it. It opens in your own web browser.",
            "• In Images, only when you download: GitHub for the image engine and Hugging Face for the models. Descriptions and pictures are made on this computer and never sent.",
            "• Links you click in an answer open in your web browser.",
            "Fleece itself sends nothing anywhere else.",
        ],
    },
    Section {
        heading: "Running code",
        body: &["Run and the output panel start programs on your computer with your permissions, the same as typing the command yourself. Read changes the assistant suggests before you apply or run them."],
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
    egui::ScrollArea::vertical().max_height(420.0).auto_shrink([false, true]).show(ui, |ui| {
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
