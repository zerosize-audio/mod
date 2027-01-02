//! What synths that are already installed expect of us.
//!
//! Also see `later.rs`, for what we expect of synths that are still to come.
//!
//! If a test here fails, either undo the change, or give [`LAYOUT`] a new number and write down the new format.

#![allow(unsafe_code)]

use std::{
    fmt::Write,
    mem::{offset_of, size_of},
};

use iceoryx2::prelude::ZeroCopySend;
use zerosize_xmod::{
    Card, Edit, Rate,
    link::{CHUNK, CHUNKS, CONTROL_STEP},
};

use crate::{LAYOUT, memory::*, register::Entry};

macro_rules! fields {
    ($text:ident, $($type:ident { $($field:ident)* })*) => {
        $(
            write!($text, "{} {}:", stringify!($type), size_of::<$type>()).unwrap();
            $(write!($text, " {} {}", stringify!($field), offset_of!($type, $field)).unwrap();)*
            $text.push('\n');
        )*
    };
}

#[test]
fn the_memory_is_laid_out_as_ever() {
    let mut text = String::new();
    writeln!(text, "{CHUNKS} chunks of {CHUNK}, a value every {CONTROL_STEP}").unwrap();
    writeln!(text, "{PAGES} pages of {PAGE}, {POSTS} posts of {POST}, {STATES} states, keys {HEAD:x} {STATE:x}")
        .unwrap();
    writeln!(text, "hash {:x}, short {:x}", hash(b"xmod"), short("xmod")).unwrap();
    fields! { text,
        RawChunk { position len samples }
        RawHead { start end stream song rate trail state }
        BoardHead { revision hash len states posted }
        Post { number to session len text }
        RawState { route source dest state delay level }
    }
    let id = zerosize_xmod::InstanceId(0x1234);
    writeln!(text, "{} {}", split(id)[0], name("lane", id, 0xAB).unwrap()).unwrap();
    assert_eq!(LAYOUT, 1);
    // Line by line, because Git may give a file other line ends on Windows.
    assert!(text.lines().eq(include_str!("frozen/memory.txt").lines()), "{text}");
}

#[test]
fn the_register_is_written_as_ever() {
    // For all layouts: this is how different ones see each other.
    let file = "00000000000000000000000000001234.00000000000000ab.7.json";
    let entry = Entry::parse(file).unwrap();
    assert_eq!((entry.id.0, entry.session, entry.layout), (0x1234, 0xAB, 7));
    assert_eq!(entry.file(), file);
}

/// A card and edits as the first synths write them.
#[test]
fn old_texts_are_understood() {
    let card: Card = serde_json::from_str(include_str!("frozen/card.json")).unwrap();
    assert_eq!((card.name.as_str(), card.sources.len(), card.dests.len(), card.routes.len()), ("PROBE", 11, 3, 1));
    assert_eq!((card.wait, card.needs), (0, 0));
    for (line, is) in include_str!("frozen/edits.txt").lines().zip(["Put", "Remove", "Rename", "MuteAll"]) {
        let edit: Edit = serde_json::from_str(line).unwrap();
        assert!(format!("{edit:?}").starts_with(is), "{edit:?}");
        // They have to understand ours as well.
        assert_eq!(serde_json::to_string(&edit).unwrap(), line);
    }
}

/// Synths that know nothing of a new field skip it. They cannot do without one that they know.
#[test]
fn a_new_card_has_everything_that_old_ones_need() {
    let old: serde_json::Value = serde_json::from_str(include_str!("frozen/card.json")).unwrap();
    let card: Card = serde_json::from_value(old.clone()).unwrap();
    let new = serde_json::to_value(&card).unwrap();
    for (field, value) in old.as_object().unwrap() {
        assert_eq!(new.get(field), Some(value), "{field}");
    }
}

/// iceoryx2 compares these, and refuses other versions of itself.
#[test]
fn iceoryx2_and_the_names_of_types_stay() {
    macro_rules! same {
        ($($type:ident)*) => {
            // SAFETY: nothing is done with the name but to compare it.
            $(assert_eq!(unsafe { $type::type_name() }, concat!("zerosize_xmod_link::memory::", stringify!($type)));)*
        };
    }
    same!(RawChunk RawHead Page BoardHead Post RawState States);
    let used: Vec<_> = include_str!("../Cargo.toml").lines().filter(|l| l.starts_with("iceoryx2")).collect();
    assert!(used.len() == 6 && used.iter().all(|l| l.ends_with(r#" = "=0.11.0""#)), "{used:?}");
}

/// The words for kinds of ports. A new one is added here; an old one stays.
#[test]
fn the_words_in_cards_stay() {
    use zerosize_xmod::{RouteState, Shape, Unit};
    let words = |list: String| list.replace('"', "");
    let units =
        [Unit::Normalized, Unit::Semitones, Unit::Octaves, Unit::Cycles, Unit::LinearFm, Unit::Gain, Unit::Sample];
    assert_eq!(
        words(serde_json::to_string(&units).unwrap()),
        "[Normalized,Semitones,Octaves,Cycles,LinearFm,Gain,Sample]"
    );
    assert_eq!(words(serde_json::to_string(&[Shape::Linear, Shape::Squared, Shape::S]).unwrap()), "[Linear,Squared,S]");
    assert_eq!(words(serde_json::to_string(&[Rate::Control, Rate::Audio]).unwrap()), "[Control,Audio]");
    assert_eq!(words(serde_json::to_string(&Rate::Notes).unwrap()), "Notes");
    // These travel as numbers.
    let states: Vec<_> = RouteState::ALL.iter().map(|s| (*s as u32, format!("{s:?}"))).collect();
    let expected = ["Waiting", "Live", "Late", "Stopped", "OtherRate", "NoLane"];
    assert!(states.iter().map(|(n, s)| (*n, s.as_str())).eq((0..).zip(expected)), "{states:?}");
    assert_eq!(zerosize_xmod::link::CARD, PAGE * PAGES as usize);
}
