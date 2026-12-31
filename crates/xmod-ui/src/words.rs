//! How the page writes ports, units and states.

use zerosize_xmod::{Card, Route, RouteState, RouteStatus, Shape, Unit};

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
    Some(card?.dests.iter().find(|d| d.id == route.to.port)?.name.to_uppercase())
}

pub(crate) const SHAPES: [(Shape, &str); 3] =
    [(Shape::Linear, "LINEAR"), (Shape::Squared, "SQUARED"), (Shape::S, "S-CURVE")];

/// The text of a value in a table like the one above.
pub(crate) fn of<T: PartialEq + Copy>(table: &[(T, &'static str)], value: T) -> &'static str {
    table.iter().find(|(v, _)| *v == value).map_or("OTHER", |(_, text)| text)
}

pub(crate) fn source(route: &Route, card: Option<&Card>) -> String {
    let id = &route.from.port;
    let source = card.and_then(|c| c.sources.iter().find(|s| s.id == *id));
    source.map_or_else(|| format!("{} ?", id.to_uppercase()), |s| port(&s.group, &s.name))
}

pub(crate) fn dest(route: &Route, card: Option<&Card>) -> String {
    let id = &route.to.port;
    let dest = card.and_then(|c| c.dests.iter().find(|d| d.id == *id));
    dest.map_or_else(|| format!("{} ?", id.to_uppercase()), |d| port(&d.group, &d.name))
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
pub(crate) fn state(is_muted: bool, status: Option<&RouteStatus>) -> (&'static str, String, bool) {
    let state = status.map(|s| s.state).unwrap_or_default();
    let (text, detail, is_bad) = match state {
        _ if is_muted => ("MUTED", "", false),
        RouteState::Waiting => ("WAITING", "", false),
        RouteState::Live => ("LIVE", "", false),
        RouteState::Late => ("LATE", "CATCHING UP", true),
        RouteState::Stopped => ("STOPPED", "NO SIGNAL", false),
        RouteState::OtherRate => ("NO SOUND", "OTHER RATE", true),
        RouteState::NoLane => ("SOURCE FULL", "64 IN USE", true),
    };
    let delay = status.filter(|_| text == "LIVE").map(|s| match s.delay {
        0 => "ON TIME".into(),
        n => format!("{n} SAMPLES LATE"),
    });
    (text, delay.unwrap_or_else(|| detail.into()), is_bad)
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
