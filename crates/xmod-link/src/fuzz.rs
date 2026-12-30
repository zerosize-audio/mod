//! A neighbour that writes nonsense into its own memory. `XMOD_FUZZ_SECONDS` sets how long.

#[path = "../../xmod/tests/common/mod.rs"]
#[allow(clippy::duplicate_mod)]
mod common;

use std::time::{Duration, Instant};

use common::{FORMAT, Random, Slot};
use zerosize_xmod::{
    Card, Clock, Curve, DestRole, Edit, From, InstanceId, Rate, Route, RouteId, Shape, SourceRole, Spread, Studio, To,
    link::{CHUNK, Chunk, Head, LaneWriter},
};

use crate::{
    Shared,
    memory::{Board, Lane, RawState, short},
    register::Entry,
};

fn number(random: &mut Random) -> f64 {
    let any = random.below(u64::MAX) ^ random.below(u64::MAX) << 30;
    match random.below(6) {
        0 => f64::from_bits(any),
        1 => f64::from(f32::from_bits(any as u32)),
        2 => [0.0, -1.0, f64::NAN, f64::INFINITY, f64::MAX, 1e15][random.below(6) as usize],
        _ => any as f64 % 100_000.0,
    }
}

fn integer(random: &mut Random) -> i64 {
    match random.below(4) {
        0 => [i64::MIN, i64::MAX, -1, 1 << 50][random.below(4) as usize],
        1 => (random.below(u64::MAX) ^ random.below(u64::MAX) << 30) as i64,
        _ => random.below(200_000) as i64,
    }
}

fn head(random: &mut Random, stream: f64) -> Head {
    let mut head = Head {
        start: 0,
        end: stream as i64 + 512,
        stream,
        song: stream,
        playing: random.below(4) > 0,
        rate: 48_000.0,
        trail: 0,
    };
    match random.below(12) {
        0 => head.start = integer(random),
        1 => head.end = integer(random),
        2 => head.stream = number(random),
        3 => head.song = number(random),
        4 => head.rate = number(random),
        5 => head.trail = integer(random) as u32,
        _ => {}
    }
    head
}

fn route(random: &mut Random, me: InstanceId, victim: InstanceId) -> Route {
    let port = |r: &mut Random| ["audio", "control", "xmod.level", "", "nothing"][r.below(5) as usize].to_owned();
    let instance = |r: &mut Random| [me, victim, InstanceId(3)][r.below(3) as usize];
    let from = match random.below(4) {
        0 => From::All(SourceRole::Lfo),
        _ => From::Port { instance: instance(random), port: port(random) },
    };
    let dest = ["audio_in", "control_in", "pitch", "?"][random.below(4) as usize].to_owned();
    let to = match random.below(2) {
        0 => To::All([DestRole::Pitch, DestRole::AudioIn, DestRole::Shape][random.below(3) as usize]),
        _ => To::Port { instance: instance(random), port: dest },
    };
    let mut route = Route::new(from, to, number(random) as f32);
    route.curve = Curve {
        shape: [Shape::Linear, Shape::Squared, Shape::S][random.below(3) as usize],
        inverted: random.below(2) > 0,
    };
    let spread = number(random) as f32;
    route.spread = if random.below(2) > 0 { Spread::Time(spread) } else { Spread::Beats(spread) };
    route.include_self = random.below(2) > 0;
    route
}

fn edit(random: &mut Random, me: InstanceId, victim: InstanceId) -> Edit {
    match random.below(5) {
        0 => Edit::Amount(RouteId(random.below(50)), number(random) as f32),
        1 => Edit::Remove(RouteId(random.below(50))),
        2 => Edit::Rename("\u{0}\u{202e}x".repeat(random.below(30) as usize)),
        3 => Edit::MuteAll(random.below(8) == 0),
        _ => Edit::Put(route(random, me, victim)),
    }
}

/// Changes, removes or doubles a few bytes.
fn damage(random: &mut Random, text: &mut Vec<u8>) {
    for _ in 0..random.below(4) {
        let at = random.below(text.len().max(1) as u64) as usize;
        match random.below(3) {
            0 if at < text.len() => text[at] = random.below(256) as u8,
            1 => text.truncate(at),
            _ => text.extend_from_within(at..),
        }
    }
}

#[test]
fn nonsense_from_a_neighbour_does_no_harm() {
    let seconds = std::env::var("XMOD_FUZZ_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(4);
    let seed = std::env::var("XMOD_FUZZ_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    println!("seed {seed}, {seconds} s");
    let folder = std::env::temp_dir().join("xmod test").join(RouteId::random().to_string());
    let bad = Shared::open(&folder, 1).unwrap();
    let mut victim = Slot::new(&Studio::manual(Shared::open(&folder, 1).unwrap()), FORMAT);
    let session = bad.register.entries()[0].session;
    let (me, target) = (InstanceId(1), victim.panel.id());
    let entry = Entry { id: me, session: 9, layout: 1 };
    let _place = bad.register.enter(entry.clone()).unwrap().unwrap();
    let mut board = Board::create(&bad.node, me, 9).unwrap();
    let mut lanes: Vec<Lane> = (0..2).map(|serial| Lane::create(&bad.node, me, serial, Rate::Audio).unwrap()).collect();
    bad.register.announce(&entry, "BAD", "BAD", "1").unwrap();

    let mut random = Random(seed);
    let mut like = (*victim.panel.instances()[0]).clone();
    (like.id, like.name) = (me, "BAD".into());
    like.lanes = vec![("audio".into(), 0), ("control".into(), 1), ("xmod.level".into(), 77)];
    let ends = Instant::now() + Duration::from_secs(seconds);
    let (mut rounds, mut understood, mut moved, mut song) = (0u64, 0u64, 0u64, 0.0);
    while Instant::now() < ends {
        rounds += 1;
        if random.below(8) == 0 {
            let mut card: Card = like.clone();
            card.routes = (0..random.below(6)).map(|_| route(&mut random, me, target)).collect();
            card.amounts = [(RouteId(random.below(50)), number(&mut random) as f32)].into();
            card.lanes_full = random.below(9) == 0;
            let mut text = serde_json::to_vec(&card).unwrap();
            if random.below(3) == 0 {
                damage(&mut random, &mut text);
            }
            board.write_card(&text);
        }
        for _ in 0..random.below(3) {
            let mut text = serde_json::to_vec(&edit(&mut random, me, target)).unwrap();
            damage(&mut random, &mut text);
            board.write_post(target, session, &text);
        }
        if random.below(20) == 0 {
            let good = board.head;
            board.head.len = integer(&mut random) as u32;
            board.head.posted = integer(&mut random) as u64;
            board.head.states = integer(&mut random) as u32;
            board.write_states(&[]);
            victim.panel.tick();
            board.head = good;
        }
        let state = RawState {
            route: random.below(50),
            source: [random.below(3), 0],
            dest: if random.below(2) == 0 { short("audio_in") } else { integer(&mut random) as u32 },
            state: random.below(9) as u32,
            delay: 0,
            level: number(&mut random) as f32,
        };
        board.write_states(&[state; 3]);
        for lane in &mut lanes {
            for i in 0..4 {
                let position = (song as i64 / CHUNK as i64 + i) * CHUNK as i64;
                let odd = random.below(30) == 0;
                let position = if odd { integer(&mut random).max(0) / 128 * 128 } else { position };
                let len = if odd { integer(&mut random) as u32 } else { CHUNK as u32 };
                let samples = std::array::from_fn(|_| number(&mut random) as f32);
                lane.chunk(&Chunk { position, len, samples });
            }
            lane.head(&head(&mut random, song));
        }

        if random.below(4) == 0 {
            victim.panel.tick();
        }
        victim.out.clear();
        let n = 1 + random.below(512) as usize;
        victim.render(n, Clock { song, playing: random.below(4) > 0, tempo: number(&mut random) });
        song += n as f64;
        for [audio, control] in &victim.out {
            assert!(audio.abs() <= 4.0 && control.abs() <= 1.0, "{audio} {control}");
        }
        moved += u64::from(victim.out.iter().any(|x| x[0] != 0.0));
        understood += u64::from(victim.panel.instances().len() == 2);
        for status in victim.panel.status() {
            assert!(status.level.is_finite());
        }
        if victim.panel.routes().len() > 60 {
            // Otherwise the nonsense crowds out everything else.
            victim.panel.routes().iter().for_each(|r| victim.panel.remove(r.id));
            victim.panel.mute_all(false);
        }
    }
    println!("{rounds} rounds, neighbour understood in {understood}, output moved in {moved}");
    assert!(understood * 2 > rounds && moved * 10 > rounds);
}
