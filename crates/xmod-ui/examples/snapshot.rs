//! Draws the page into PNG files, without a window:
//! `cargo run -p zerosize-xmod-ui --example snapshot -- target/snapshots`

#[path = "../tests/support/mod.rs"]
mod support;

use support::{Rack, Screen};
use zerosize_ui::Skin;

fn main() {
    let folder = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "target/snapshots".into()));
    std::fs::create_dir_all(&folder).expect("a folder for the pictures");
    let skins = [
        ("studio", Skin::STUDIO, 6),
        ("blueprint", Skin::BLUEPRINT, 6),
        ("silver", Skin::SILVER, 6),
        ("custom", Skin::from_hex(0x16_24_1A, 0xE6_F0_DC, 0xF5_B4_00), 6),
        ("one", Skin::STUDIO, 1),
        ("two", Skin::STUDIO, 2),
        ("ten", Skin::STUDIO, 10),
    ];
    std::thread::scope(|scope| {
        for (name, skin, count) in skins {
            let folder = &folder;
            scope.spawn(move || {
                let mut rack = Rack::new(count);
                rack.connect_some();
                let mut screen = Screen::new(&rack.panels[usize::from(count > 1)], skin, 2.0);
                if (2..=6).contains(&count) {
                    screen.click(screen.cell("HELIOSYN 1", "VXT 1"));
                }
                screen.draw().save(&folder.join(format!("{name}.png")));
            });
        }
    });
}
