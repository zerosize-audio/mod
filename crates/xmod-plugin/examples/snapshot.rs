//! Draws every page of the editor to PNG files, with a song running through the plugin.
//!
//! `cargo run --example snapshot -- <directory> [scale]`

#[path = "support/demo.rs"]
mod demo;
#[path = "support/headless.rs"]
mod headless;
mod support;

use std::path::PathBuf;

use headless::Rig;
use xmod::ui::{DESIGN, SKIN, TABS, View};
use zerosize_xmod::Studio;
use zerosize_xmod_modules::Controller;

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(args.next().unwrap_or_else(|| "target/snapshots".to_owned()));
    let scale: f32 = args.next().map_or(1.0, |s| s.parse().expect("a scale"));
    std::fs::create_dir_all(&dir).expect("the directory");
    // Name, page, slot, and whether the patch is the second one.
    let pages = [
        ("home", 0, 2, false),
        ("lfo", 1, 0, false),
        ("s+h", 1, 6, false),
        ("steps", 1, 2, false),
        ("env", 1, 4, false),
        ("empty", 1, 3, false),
        ("matrix", 2, 2, false),
        ("midi", 3, 0, true),
        ("xmod", 4, 0, false),
        ("home-2", 0, 0, true),
    ];
    let kinds = [
        "curve", "follow", "drift", "euclid", "arp", "melody", "keys", "math", "chaos", "turing", "cells", "chords",
        "echo", "divide", "formula",
    ];
    let modules = (0..).zip(kinds).map(|(slot, name)| (name, 1, slot, true));
    for (name, tab, slot, second) in pages.into_iter().chain(modules) {
        let mut rig = Rig::new(Studio::loopback);
        let params = rig.params().clone();
        params.edit(&rig.gui.param_setter(), |patch| {
            *patch = if second { demo::more() } else { demo::patch() };
        });
        // To the ninth bar.
        rig.frame = 8 * 96_000 - 200 * headless::BLOCK;
        rig.keys(&[50, 53, 57, 60], true);
        for (controller, value) in
            [(Controller::Bend, 0.3), (Controller::Pressure, 0.2), (Controller::Cc(1), 0.35), (Controller::Cc(74), 0.6)]
        {
            rig.player.control(0, controller, value);
        }
        rig.run(20);
        let mut view = View::new(params);
        view.open(tab, slot);
        view.open_cell(2, 4);
        // Some displays show what has been.
        let ctx = egui::Context::default();
        zerosize_ui::install(&ctx, SKIN);
        for _ in 0..240 {
            let input = egui::RawInput::default();
            let mut out = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| view.draw(ui, &rig.gui));
            });
            // Nobody looks at these.
            out.textures_delta.clear();
            rig.run(1);
        }
        let size = egui::vec2(DESIGN.0 as f32, DESIGN.1 as f32);
        let image = support::render(SKIN, size, scale, |ui| {
            view.draw(ui, &rig.gui);
            rig.run(1);
        });
        let path = dir.join(format!("{name}.png"));
        image.save(&path);
        println!("{} {}", path.display(), TABS[tab]);
    }
}
