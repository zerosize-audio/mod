//! What the modules are about to play. Since the position decides it, the pages can show what comes next, not only what
//! has been.

use egui::{Rect, Ui, pos2, vec2};
use zerosize_xmod_modules::{DIVISIONS, Kind, Patch, Program, SLOTS, Slot, Stretch, Trace, bend};

use super::{
    Cx, MODULE, draw,
    editors::{Values, curve},
};

/// Points of a small display, and of the one in the editor.
const SMALL: usize = 192;
const LARGE: usize = 768;
/// Below this many beats, nobody could follow the line that shows where the song is.
const SHORTEST: f64 = 0.4;

/// One module over a stretch of the song.
pub struct Scope {
    pub stretch: Stretch,
    pub trace: Trace,
    points: usize,
}

impl Scope {
    /// Where the song is in it, from 0 to 1.
    pub fn now(&self, beat: f64) -> Option<f32> {
        let x = (beat - self.stretch.from) / self.stretch.beats;
        (self.stretch.beats >= SHORTEST && (0.0..1.0).contains(&x)).then_some(x as f32)
    }
}

#[derive(Default)]
pub struct Scopes {
    patch: Patch,
    slots: [Option<Scope>; SLOTS],
    /// Loops in the matrix.
    pub loops: Vec<Vec<usize>>,
}

/// How much of the song a module's display shows, in beats.
fn length(module: &Slot, bar: f64, tempo: f64) -> f64 {
    let at = |index: usize| {
        let span = module.kind.span(index, &module.values);
        span.map_or(0.0, |span| f64::from(span.at(module.values[index])))
    };
    let division = |index: usize| DIVISIONS[at(index) as usize].beats(bar);
    let of = |id: &str| module.kind.table().find(id).unwrap_or(0);
    let step = || division(of("step"));
    let length = match module.kind {
        Kind::Lfo if at(of("mode")) > 0.5 => 2.0 * tempo / 60.0 / at(0).max(1e-3),
        Kind::Lfo => 2.0 * division(0),
        Kind::Hold => 16.0 * division(0),
        Kind::Steps => at(0) * division(of("step")),
        Kind::Env | Kind::Follow | Kind::Keys => bar,
        Kind::Curve => division(of("length")) / curve::speed(module),
        Kind::Drift => 8.0 * division(0),
        Kind::Euclid => (0..4).map(|ring| at(of(&format!("l{}", ring + 1)))).fold(1.0, f64::max) * step(),
        Kind::Arp | Kind::Cells => 16.0 * step(),
        Kind::Melody => 4.0 * f64::from(1 << at(of("length")) as u32) * bar,
        Kind::Math | Kind::Echo | Kind::Formula => 2.0 * bar,
        Kind::Chaos => 4.0 * division(0),
        Kind::Turing => at(0) * step(),
        Kind::Chords => (1..=16).map(|i| at(of(&format!("l{i}")))).sum::<f64>().max(1.0) * step(),
        Kind::Divide => 32.0 * step(),
    };
    // A song of several hours is the most that there is to show.
    length.clamp(1e-4, 4096.0)
}

impl Scopes {
    pub fn follow(&mut self, cx: &Cx) {
        if self.patch != cx.patch {
            self.patch.clone_from(&cx.patch);
            self.slots = std::array::from_fn(|_| None);
            self.loops = Program::new(&cx.patch).loops().to_vec();
        }
    }

    /// The display of a slot, made when it is needed.
    pub fn get(&mut self, cx: &Cx, slot: usize, tab: usize) -> Option<&Scope> {
        let module = self.patch.slots[slot].as_ref()?;
        let (bar, tempo) = (cx.now.bar.max(0.25), cx.now.tempo.max(1.0));
        let beats = length(module, bar, tempo);
        // It starts again with each phrase, so the display does too.
        let phrase = Values(module).phrase(bar).map_or(0.0, |phrase| (cx.now.beat / phrase).floor() * phrase);
        let from = if beats < SHORTEST { 0.0 } else { phrase + ((cx.now.beat - phrase) / beats).floor() * beats };
        let stretch = Stretch { from, beats, tempo, bar };
        let points = if tab == MODULE { LARGE } else { SMALL };
        let place = &mut self.slots[slot];
        if place.as_ref().is_none_or(|old| old.stretch != stretch || old.points < points) {
            *place = Some(Scope { stretch, trace: Trace::new(&self.patch, stretch, points), points });
        }
        place.as_ref()
    }
}

/// The values of an output from 0 to 1, as they are drawn.
pub fn upright<'a>(
    module: &Slot,
    trace: &'a Trace,
    slot: usize,
    output: usize,
) -> impl ExactSizeIterator<Item = f32> + 'a {
    let bipolar = module.kind.is_bipolar(output, &module.values);
    trace.output(slot, output).iter().map(move |y| if bipolar { f32::midpoint(*y, 1.0) } else { *y })
}

/// A module at a glance.
pub fn mini(ui: &Ui, cx: &Cx, scopes: &mut Scopes, slot: usize, at: Rect) {
    let Some(module) = cx.slot(slot) else { return };
    let (ink, dim, accent) = (cx.skin.ink, cx.skin.ink_off(), cx.skin.accent);
    if module.kind == Kind::Env {
        let shape = Envelope::new(module);
        let (curve, meter) = (at.with_max_x(at.right() - 9.0), at.with_min_x(at.right() - 3.0));
        draw::curve(ui, curve, (0..=64).map(|i| shape.at(i as f32 / 64.0)).collect::<Vec<_>>().into_iter(), 1.6, ink);
        // How far it is open. Which stage it is in is not known here, so this stands beside the curve.
        let open = cx.now.outputs[slot][0].clamp(0.0, 1.0);
        ui.painter().rect_filled(meter, 1, cx.skin.line());
        ui.painter().rect_filled(meter.with_min_y(at.bottom() - open * at.height()), 1, accent);
        return;
    }
    if matches!(module.kind, Kind::Follow | Kind::Keys) {
        // Nobody knows what comes, so this is how it stands now.
        for (output, x) in [0.0, 0.25, 0.5, 0.75].into_iter().enumerate() {
            let value = cx.now.outputs[slot][output].abs().clamp(0.0, 1.0);
            let place = Rect::from_min_size(at.min + vec2(x * at.width(), 0.0), vec2(at.width() * 0.18, at.height()));
            ui.painter().rect_filled(place, 1, cx.skin.line());
            let bar = place.with_min_y(at.bottom() - value.max(0.06) * at.height());
            ui.painter().rect_filled(bar, 1, if output == 0 { accent } else { ink });
        }
        return;
    }
    let beat = cx.now.beat;
    let Some(scope) = scopes.get(cx, slot, 0) else { return };
    let now = scope.now(beat);
    if module.kind.plays() && scope.trace.notes(slot).next().is_some() {
        let (low, high) = scope.trace.notes(slot).fold((127, 0), |(a, b), n| (a.min(n.key), b.max(n.key)));
        let middle = f32::midpoint(f32::from(low), f32::from(high));
        let range = (f32::from(high) - f32::from(low)).max(7.0);
        for note in scope.trace.notes(slot) {
            let y = at.center().y - (f32::from(note.key) - middle) / range * (at.height() - 4.0);
            let x = note.at.map(|x| at.left() + x * at.width());
            let sounds = now.is_some_and(|now| (note.at[0]..note.at[1]).contains(&now));
            let bar = Rect::from_min_max(pos2(x[0], y - 1.8), pos2(x[1].max(x[0] + 2.0), y + 1.8));
            ui.painter().rect_filled(bar, 1, if sounds { accent } else { ink });
        }
    } else {
        for output in (0..if at.height() > 20.0 { 2 } else { 1 }).rev() {
            let (width, color) = if output == 0 { (1.6, ink) } else { (1.0, dim) };
            draw::curve(ui, at, upright(module, &scope.trace, slot, output), width, color);
        }
        if let Some(x) = now {
            let values = upright(module, &scope.trace, slot, 0);
            let i = (x * values.len() as f32) as usize;
            let y = values.into_iter().nth(i).unwrap_or(0.0);
            ui.painter().circle_filled(at.lerp_inside(vec2(x, 1.0 - y)), 2.8, accent);
        }
    }
}

/// The shape of an envelope, with each stage as wide as its knob is turned up.
pub struct Envelope {
    /// Where delay, attack, hold, decay, sustain and release end.
    pub ends: [f32; 6],
    pub sustain: f32,
    curve: f64,
    /// The width of a knob that is turned all the way up.
    pub scale: f32,
}

impl Envelope {
    /// What the sustain takes, as long as it may last.
    const SUSTAIN: f32 = 0.18;

    pub fn new(module: &Slot) -> Self {
        let v = &module.values;
        let sum: f32 = [v[0], v[1], v[2], v[3], v[5]].iter().sum();
        let scale = ((1.0 - Self::SUSTAIN) / sum.max(1e-3)).min(1.2);
        let mut ends = [0.0; 6];
        let mut x = 0.0;
        let widths = [v[0] * scale, v[1] * scale, v[2] * scale, v[3] * scale, Self::SUSTAIN, v[5] * scale];
        for (end, width) in ends.iter_mut().zip(widths) {
            x += width;
            *end = x;
        }
        let curve = module.kind.span(6, v).map_or(0.0, |span| f64::from(span.at(v[6])));
        Self { ends, sustain: v[4], curve, scale }
    }

    /// The level at a place from 0 to 1.
    pub fn at(&self, x: f32) -> f32 {
        let stage = self.ends.iter().position(|end| x < *end).unwrap_or(6);
        let start = if stage == 0 { 0.0 } else { self.ends[stage - 1] };
        let part = self.ends.get(stage).map_or(1.0, |end| (x - start) / (end - start).max(1e-6));
        let part = bend(part.into(), self.curve) as f32;
        match stage {
            1 => part,
            2 => 1.0,
            3 => 1.0 + (self.sustain - 1.0) * part,
            4 => self.sustain,
            5 => self.sustain * (1.0 - part),
            _ => 0.0,
        }
    }
}
