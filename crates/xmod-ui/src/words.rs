//! How the page writes ports, units and states.

use zerosize_xmod::{Card, DestRole, From, Route, RouteState, RouteStatus, Shape, SourceRole, Spread, To, Unit};

pub(crate) fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "S" })
}

/// `OSC 1` and `TIME` make `OSC 1 TIME`, `LFO` and `LFO 1` make `LFO 1`.
pub(crate) fn port(group: &str, name: &str) -> String {
    let (group, name) = (group.to_uppercase(), name.to_uppercase());
    if group == "SYNTH" || name.starts_with(&group) { name } else { format!("{group} {name}") }
}

/// The same without its group, for narrow places.
pub(crate) fn short(route: &Route, card: Option<&Card>) -> Option<String> {
    let To::Port { port, .. } = &route.to else { return None };
    Some(card?.dests.iter().find(|d| d.id == *port)?.name.to_uppercase())
}

pub(crate) const SOURCE_ROLES: [(SourceRole, &str); 7] = [
    (SourceRole::Audio, "AUDIO"),
    (SourceRole::Level, "LEVEL"),
    (SourceRole::Gate, "GATE"),
    (SourceRole::Velocity, "VELOCITY"),
    (SourceRole::Note, "NOTE"),
    (SourceRole::Lfo, "LFO"),
    (SourceRole::Env, "ENV"),
];

pub(crate) const DEST_ROLES: [(DestRole, &str); 7] = [
    (DestRole::Pitch, "PITCH"),
    (DestRole::Cutoff, "CUTOFF"),
    (DestRole::Resonance, "RESONANCE"),
    (DestRole::Shape, "SHAPE"),
    (DestRole::Level, "LEVEL"),
    (DestRole::Pan, "PAN"),
    (DestRole::AudioIn, "AUDIO IN"),
];

pub(crate) const SHAPES: [(Shape, &str); 3] =
    [(Shape::Linear, "LINEAR"), (Shape::Squared, "SQUARED"), (Shape::S, "S-CURVE")];

pub(crate) const SPREADS: [(Spread, &str); 13] = [
    (Spread::Time(0.0), "OFF"),
    (Spread::Time(5.0), "5 MS"),
    (Spread::Time(10.0), "10 MS"),
    (Spread::Time(20.0), "20 MS"),
    (Spread::Time(50.0), "50 MS"),
    (Spread::Time(100.0), "100 MS"),
    (Spread::Beats(0.125), "1/32"),
    (Spread::Beats(0.25), "1/16"),
    (Spread::Beats(1.0 / 3.0), "1/8 T"),
    (Spread::Beats(0.5), "1/8"),
    (Spread::Beats(1.0), "1/4"),
    (Spread::Beats(2.0), "1/2"),
    (Spread::Beats(4.0), "1/1"),
];

/// The text of a value in one of the tables above.
pub(crate) fn of<T: PartialEq + Copy>(table: &[(T, &'static str)], value: T) -> &'static str {
    table.iter().find(|(v, _)| *v == value).map_or("OTHER", |(_, text)| text)
}

pub(crate) fn source(route: &Route, card: Option<&Card>) -> String {
    match &route.from {
        From::Port { port: id, .. } => card
            .and_then(|c| c.sources.iter().find(|s| s.id == *id))
            .map_or_else(|| format!("{} ?", id.to_uppercase()), |s| port(&s.group, &s.name)),
        From::All(role) => of(&SOURCE_ROLES, *role).into(),
    }
}

pub(crate) fn dest(route: &Route, card: Option<&Card>) -> String {
    match &route.to {
        To::Port { port: id, .. } => card
            .and_then(|c| c.dests.iter().find(|d| d.id == *id))
            .map_or_else(|| format!("{} ?", id.to_uppercase()), |d| port(&d.group, &d.name)),
        To::All(role) => of(&DEST_ROLES, *role).into(),
    }
}

/// What a unit is multiplied with and called.
const fn unit(unit: Unit) -> (f32, &'static str) {
    match unit {
        Unit::Semitones => (1.0, "ST"),
        Unit::Octaves => (1.0, "OCT"),
        Unit::Cycles => (1.0, "CYC"),
        Unit::LinearFm => (1.0, "FM"),
        Unit::Normalized | Unit::Gain | Unit::Sample => (100.0, "%"),
    }
}

pub(crate) fn depth(value: f32, of: Unit) -> String {
    let (scale, name) = unit(of);
    let value = value * scale;
    if scale > 1.0 { format!("{value:+.0} {name}") } else { format!("{value:+.2} {name}") }
}

/// Reads what [`depth`] writes, with or without the unit.
pub(crate) fn read_depth(text: &str, of: Unit) -> Option<f32> {
    let number = text.trim().trim_end_matches(|c: char| c.is_alphabetic() || c == '%' || c == ' ');
    let value: f32 = number.replace(',', ".").parse().ok()?;
    value.is_finite().then(|| value / unit(of).0)
}

/// How a route is doing, in two lines. The flag says that something is wrong.
pub(crate) fn state(route: &Route, muted: bool, status: &[&RouteStatus]) -> (String, String, bool) {
    use RouteState::{Late, Live, NoLane, OtherRate, Stopped, Waiting};
    if route.muted || muted {
        return ("MUTED".into(), String::new(), false);
    }
    let Some(first) = status.first() else { return ("NO SYNTH".into(), "TAKES PART".into(), false) };
    let count = |state| status.iter().filter(|s| s.state == state).count();
    let some = |text: &str, n| if status.len() > 1 { format!("{text} {n}/{}", status.len()) } else { text.into() };
    for (state, text, why, is_bad) in [
        (NoLane, "SOURCE FULL", "64 IN USE", true),
        (OtherRate, "NO SOUND", "OTHER RATE", true),
        (Stopped, "STOPPED", "NO SIGNAL", false),
        (Late, "LATE", "CATCHING UP", true),
        (Waiting, "WAITING", "", false),
    ] {
        if count(state) > 0 {
            return (some(text, count(state)), why.into(), is_bad);
        }
    }
    let longest = status.iter().map(|s| s.delay).max().unwrap_or(first.delay);
    (some("LIVE", count(Live)), format!("{longest} SAMPLES"), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_depth_reads_back() {
        for (value, of, text) in [
            (1.4, Unit::Octaves, "+1.40 OCT"),
            (-7.0, Unit::Semitones, "-7.00 ST"),
            (0.5, Unit::Gain, "+50 %"),
            (0.25, Unit::LinearFm, "+0.25 FM"),
        ] {
            assert_eq!(depth(value, of), text);
            assert_eq!(read_depth(text, of), Some(value));
        }
        assert_eq!(read_depth("1,5", Unit::Octaves), Some(1.5));
        assert_eq!(read_depth("much", Unit::Octaves), None);
        assert_eq!(read_depth("inf", Unit::Octaves), None);
    }

    #[test]
    fn ports_do_not_repeat_their_group() {
        assert_eq!(port("OSC 1", "TIME"), "OSC 1 TIME");
        assert_eq!(port("LFO", "LFO 1"), "LFO 1");
        assert_eq!(port("SYNTH", "AUDIO"), "AUDIO");
    }
}
