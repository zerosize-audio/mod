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

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(args.next().unwrap_or_else(|| "target/snapshots".to_owned()));
    let scale: f32 = args.next().map_or(1.0, |s| s.parse().expect("a scale"));
    std::fs::create_dir_all(&dir).expect("the directory");
    let shots = [
        ("home", 0, 2),
        ("lfo", 1, 0),
        ("s+h", 1, 6),
        ("steps", 1, 2),
        ("env", 1, 4),
        ("empty", 1, 3),
        ("matrix", 2, 2),
        ("xmod", 3, 0),
    ];
    for (name, tab, slot) in shots {
        let mut rig = Rig::new(Studio::loopback);
        let params = rig.params().clone();
        params.edit(&rig.gui.param_setter(), |patch| *patch = demo::patch());
        // To the ninth bar.
        rig.frame = 8 * 96_000;
        rig.run(20);
        let mut view = View::new(params);
        view.open(tab, slot);
        view.open_cell(2, 4);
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
