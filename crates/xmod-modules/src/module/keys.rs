//! KEYS: what is played on a keyboard, as notes and as values.

use super::{Ctx, Edge, Event, Input, Out, TICK, bend, voices::pitch};
use crate::{
    midi::Controller,
    param::{Param, Span, Table},
};

const LOW: usize = 0;
const HIGH: usize = 1;
const BEND: usize = 2;
const CURVE: usize = 3;
const GLIDE: usize = 4;
const SMOOTH: usize = 5;
const DEPTH: usize = 6;
const OFFSET: usize = 7;
const CHANNEL: usize = 8;
const PRIORITY: usize = 9;
const CONTROL: usize = 10;
const SUSTAIN: usize = 11;

const CHANNELS: [&str; 17] =
    ["ALL", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16"];

pub(super) const TABLE: Table = Table::new(&[
    Param::new("k1", "LOW KEY", Span::Key(0, 127), 0.0),
    Param::new("k2", "HIGH KEY", Span::Key(0, 127), 127.0),
    Param::new("k3", "BEND", Span::Whole(0, 24), 2.0),
    Param::new("k4", "VEL CURVE", Span::Bipolar, 0.0),
    Param::new("k5", "GLIDE", Span::Seconds(5.0), 0.0),
    Param::new("k6", "CC SMOOTH", Span::Seconds(1.0), 0.01),
    super::depth(),
    super::offset(),
    Param::new("channel", "CH", Span::Choice(&CHANNELS), 0.0),
    Param::new("priority", "PRIORITY", Span::Choice(&["LAST", "LOW", "HIGH"]), 0.0),
    Param::new(
        "control",
        "D IS",
        Span::Choice(&["PRESSURE", "MOD WHEEL", "PITCH BEND", "BREATH", "EXPRESSION", "BRIGHTNESS"]),
        0.0,
    ),
    Param::new("sustain", "SUSTAIN", Span::Choice(&["NOT USED", "CC 64"]), 1.0),
]);

const CONTROLLERS: [Controller; 6] = [
    Controller::Pressure,
    Controller::Cc(1),
    Controller::Bend,
    Controller::Cc(2),
    Controller::Cc(11),
    Controller::Cc(74),
];

pub(super) fn is_bipolar(values: &[f32]) -> bool {
    TABLE.at(values, CONTROL) as usize == 2
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Keys {
    /// Keys that are pressed, and those that sound because of the pedal too.
    pressed: u128,
    held: u128,
    velocity: [f32; 128],
    /// When each was pressed, to know which is the last.
    when: [u32; 128],
    count: u32,
    key: Option<u8>,
    loud: f32,
    pitch: f32,
    /// How much the pitch moves in a frame.
    speed: f32,
    control: f32,
    reset: Edge,
}

impl Default for Keys {
    fn default() -> Self {
        Self {
            pressed: 0,
            held: 0,
            velocity: [0.0; 128],
            when: [0; 128],
            count: 0,
            key: None,
            loud: 0.0,
            pitch: 0.0,
            speed: 0.0,
            control: 0.0,
            reset: Edge(false),
        }
    }
}

fn each(keys: u128) -> impl Iterator<Item = u8> {
    (0..128).filter(move |key| keys & 1 << key != 0)
}

impl Keys {
    pub fn run(&mut self, ctx: &Ctx<'_>, out: &mut Out) {
        if ctx.fresh {
            if ctx.played {
                *self = Self { control: self.control, ..Self::default() };
                for key in each(ctx.held.keys) {
                    self.press(ctx, out, key, ctx.held.velocity[usize::from(key)], 0, 0);
                }
            } else {
                // Keys stay pressed wherever the song goes, and the others have to hear it.
                each(self.held).for_each(|key| self.say(out, key, 0));
            }
        }
        let control = CONTROLLERS[ctx.at(CONTROL) as usize];
        let to = ctx.midi.get(control);
        let low = if control == Controller::Bend { -1.0 } else { 0.0 };
        let smooth = ctx.at(SMOOTH) * ctx.song.rate as f32;
        let part = if smooth < 1.0 { 1.0 } else { 1.0 - (-(TICK as f32) / smooth).exp() };
        self.control += part * (to - self.control);
        let pedal = ctx.at(SUSTAIN) > 0.5 && ctx.midi.cc[64] >= 0.5;
        let bent = ctx.midi.bend * ctx.at(BEND) / 60.0;

        let mut events = ctx.notes.iter().peekable();
        for i in 0..TICK {
            if ctx.input(Input::Reset).is_some_and(|lane| self.reset.rises(lane[i])) {
                self.pressed = 0;
                self.release(ctx, out, self.held, i);
            }
            while let Some(event) = events.next_if(|e| usize::from(e.at) <= i) {
                let bit = 1 << event.key;
                if event.on {
                    self.press(ctx, out, event.key, event.velocity, event.channel, i);
                } else {
                    self.pressed &= !bit;
                }
            }
            if !pedal && self.held & !self.pressed != 0 {
                self.release(ctx, out, self.held & !self.pressed, i);
            }
            let goal = self.key.map_or(self.pitch, |key| pitch(f32::from(key)));
            let left = goal - self.pitch;
            self.pitch = if left.abs() <= self.speed || self.speed == 0.0 {
                goal
            } else {
                self.pitch + self.speed.copysign(left)
            };
            out.lanes[0][i] = (self.pitch + bent).clamp(-1.0, 1.0);
            out.lanes[1][i] = self.loud;
            out.lanes[2][i] = f32::from(u8::from(self.held != 0));
        }
        out.notes.sort();
        let last = out.ends[3];
        out.end_with_last();
        let level = (ctx.at(OFFSET) + ctx.at(DEPTH) * self.control).clamp(low, 1.0);
        out.ends[3] = if ctx.fresh { level } else { last };
        out.line(3, level);
    }

    fn say(&self, out: &mut Out, key: u8, at: usize) {
        let velocity = self.velocity[usize::from(key)];
        out.notes.push(Event { at: at as u8, on: true, key, velocity, channel: 0 });
    }

    fn press(&mut self, ctx: &Ctx<'_>, out: &mut Out, key: u8, velocity: f32, channel: u8, at: usize) {
        let (low, high) = (ctx.at(LOW) as u8, ctx.at(HIGH) as u8);
        let wanted = ctx.at(CHANNEL) as u8;
        // The knobs may cross, which leaves out the middle.
        let inside = if low <= high { (low..=high).contains(&key) } else { key >= low || key <= high };
        if !inside || wanted > 0 && wanted - 1 != channel {
            return;
        }
        let bit = 1 << key;
        if self.held & bit != 0 {
            out.notes.push(Event { at: at as u8, key, ..Event::default() });
        }
        (self.pressed, self.held) = (self.pressed | bit, self.held | bit);
        self.count = self.count.wrapping_add(1);
        self.when[usize::from(key)] = self.count;
        self.velocity[usize::from(key)] = bend(velocity.into(), ctx.at(CURVE).into()) as f32;
        self.say(out, key, at);
        self.choose(ctx);
    }

    fn release(&mut self, ctx: &Ctx<'_>, out: &mut Out, keys: u128, at: usize) {
        for key in each(keys) {
            out.notes.push(Event { at: at as u8, key, ..Event::default() });
        }
        self.held &= !keys;
        self.choose(ctx);
    }

    /// Finds the key that the outputs follow.
    fn choose(&mut self, ctx: &Ctx<'_>) {
        let key = match ctx.at(PRIORITY) as u8 {
            0 => each(self.held).max_by_key(|key| self.when[usize::from(*key)]),
            1 => each(self.held).min(),
            _ => each(self.held).max(),
        };
        let Some(key) = key else {
            // The pitch stays where the last key has left it.
            return;
        };
        if self.key == Some(key) {
            self.loud = self.velocity[usize::from(key)];
            return;
        }
        let (to, frames) = (pitch(f32::from(key)), ctx.at(GLIDE) * ctx.song.rate as f32);
        // The first key has nothing to glide from.
        self.speed = if frames < 1.0 || self.key.is_none() { 0.0 } else { (to - self.pitch).abs() / frames };
        (self.key, self.loud) = (Some(key), self.velocity[usize::from(key)]);
    }
}
