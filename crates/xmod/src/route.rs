//! Instances and the routes between them. This is what a synth saves, and what synths tell each other.

use std::{collections::BTreeMap, fmt, str::FromStr};

use serde::{
    Deserialize, Deserializer, Serialize,
    de::{DeserializeOwned, Error as _},
};

use crate::{Curve, DestInfo, DestRole, Rate, SourceInfo, SourceRole, Unit};

macro_rules! random_id {
    ($(#[$meta:meta])* $name:ident($int:ty)) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub $int);

        impl $name {
            /// A new random id.
            ///
            /// # Panics
            ///
            /// If the operating system has no random numbers.
            #[must_use]
            pub fn random() -> Self {
                let mut bytes = [0; size_of::<$int>()];
                getrandom::fill(&mut bytes).expect("the operating system provides random numbers");
                Self(<$int>::from_le_bytes(bytes))
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{:0width$x}", self.0, width = 2 * size_of::<$int>())
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({self})", stringify!($name))
            }
        }

        impl FromStr for $name {
            type Err = std::num::ParseIntError;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                <$int>::from_str_radix(s, 16).map(Self)
            }
        }

        // As text: JSON numbers do not hold this many digits.
        impl Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(self)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                String::deserialize(deserializer)?.parse().map_err(D::Error::custom)
            }
        }
    };
}

random_id! {
    /// Identifies one running plugin. No two instances ever have the same.
    InstanceId(u128)
}
random_id! {
    /// Identifies one route.
    RouteId(u64)
}

/// Where a route starts.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum From {
    /// One source of one synth.
    Port {
        /// The synth.
        instance: InstanceId,
        /// The source's id.
        port: String,
    },
    /// The sum of this source on every other synth.
    All(SourceRole),
}

/// Where a route ends.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum To {
    /// One destination of one synth.
    Port {
        /// The synth.
        instance: InstanceId,
        /// The destination's id.
        port: String,
    },
    /// Every synth that has this role.
    All(DestRole),
}

/// One connection.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Route {
    /// Identifies the route in edits.
    pub id: RouteId,
    /// Where it starts.
    pub from: From,
    /// Where it ends.
    pub to: To,
    /// Offset in the destination's unit when the source is at 1.
    pub depth: f32,
    /// Shape of the source.
    pub curve: Curve,
    /// Silent, but not forgotten.
    pub muted: bool,
    /// To ALL only: each synth hears the source this much later than the one before it.
    pub spread: Spread,
    /// To ALL only: the source's own synth takes part too.
    pub include_self: bool,
    /// To ALL only: synths that see the route for the first time take part. Switch it off once the route exists, and
    /// those that are running stay while later ones are left out.
    pub new_synths_join: bool,
}

impl Route {
    /// A plain route with a new id.
    #[must_use]
    pub fn new(from: From, to: To, depth: f32) -> Self {
        Self {
            id: RouteId::random(),
            from,
            to,
            depth,
            curve: Curve::default(),
            muted: false,
            spread: Spread::default(),
            include_self: false,
            new_synths_join: true,
        }
    }

    /// The synth that stores this route: the one it cannot work without. `None` for ALL to ALL, which is not offered.
    #[must_use]
    pub fn keeper(&self) -> Option<InstanceId> {
        match (&self.from, &self.to) {
            (_, To::Port { instance, .. }) | (From::Port { instance, .. }, To::All(_)) => Some(*instance),
            (From::All(_), To::All(_)) => None,
        }
    }

    /// Makes the route belong to a copy of the synth that kept it.
    pub(crate) fn moved(mut self, original: InstanceId, copy: InstanceId) -> Self {
        self.id = RouteId::random();
        if let From::Port { instance, .. } = &mut self.from
            && *instance == original
        {
            *instance = copy;
        }
        if let To::Port { instance, .. } = &mut self.to
            && *instance == original
        {
            *instance = copy;
        }
        self
    }

    /// Edits come from other plugins: replace what is not a usable number.
    pub(crate) fn sanitized(mut self) -> Self {
        self.depth = crate::math::sane(self.depth);
        self.spread = self.spread.sanitized();
        self
    }
}

/// How much later each synth follows than the one before it.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Spread {
    /// Milliseconds.
    Time(f32),
    /// Quarter notes, at the tempo of the synth that receives.
    Beats(f32),
}

impl Default for Spread {
    fn default() -> Self {
        Self::Time(0.0)
    }
}

impl Spread {
    /// The delay of the synth with this number.
    pub(crate) fn times(self, rank: usize) -> Self {
        match self {
            Self::Time(ms) => Self::Time(ms * rank as f32),
            Self::Beats(beats) => Self::Beats(beats * rank as f32),
        }
    }

    pub(crate) fn seconds(self, tempo: f64) -> f64 {
        match self {
            Self::Time(ms) => f64::from(ms) * 0.001,
            Self::Beats(beats) => f64::from(beats) * 60.0 / tempo,
        }
    }

    fn sanitized(self) -> Self {
        let sane = |x| crate::math::sane(x).max(0.0);
        match self {
            Self::Time(ms) => Self::Time(sane(ms).min(10_000.0)),
            Self::Beats(beats) => Self::Beats(sane(beats).min(16.0)),
        }
    }
}

/// A change that one synth asks another to make.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Edit {
    /// Add this route, or replace the one with the same id.
    Put(Route),
    /// Remove a route.
    Remove(RouteId),
    /// Set this synth's own share in a route to ALL.
    Amount(RouteId, f32),
    /// Rename the instance.
    Rename(String),
    /// Silence every route of the studio, or stop doing so.
    MuteAll(bool),
}

/// A source, as other synths see it.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[allow(missing_docs)]
pub struct SourceCard {
    pub id: String,
    pub group: String,
    pub name: String,
    pub rate: Rate,
    pub bipolar: bool,
    #[serde(deserialize_with = "known")]
    pub role: Option<SourceRole>,
}

/// A destination, as other synths see it.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[allow(missing_docs)]
pub struct DestCard {
    pub id: String,
    pub group: String,
    pub name: String,
    pub rate: Rate,
    pub unit: Unit,
    pub max_depth: f32,
    #[serde(deserialize_with = "known")]
    pub role: Option<DestRole>,
}

impl std::convert::From<&SourceInfo> for SourceCard {
    fn from(i: &SourceInfo) -> Self {
        Self {
            id: i.id.0.into(),
            group: i.group.into(),
            name: i.name.into(),
            rate: i.rate,
            bipolar: i.bipolar,
            role: i.role,
        }
    }
}

impl std::convert::From<&DestInfo> for DestCard {
    fn from(i: &DestInfo) -> Self {
        Self {
            id: i.id.0.into(),
            group: i.group.into(),
            name: i.name.into(),
            rate: i.rate,
            unit: i.unit,
            max_depth: i.max_depth,
            role: i.role,
        }
    }
}

/// Everything an instance tells the others about itself.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Card {
    /// Unique id.
    pub id: InstanceId,
    /// Name the user sees, such as `VXT 2`.
    pub name: String,
    /// The synth, such as `VXT`.
    pub synth: String,
    /// The synth's version.
    pub version: String,
    /// What it sends.
    #[serde(deserialize_with = "known_items")]
    pub sources: Vec<SourceCard>,
    /// What it accepts.
    #[serde(deserialize_with = "known_items")]
    pub dests: Vec<DestCard>,
    /// The routes it stores.
    #[serde(deserialize_with = "known_items")]
    pub routes: Vec<Route>,
    /// Its own share in routes to ALL that others store.
    pub amounts: BTreeMap<RouteId, f32>,
    /// The sources of others that it listens to.
    pub listens: Vec<(InstanceId, String)>,
    /// The sources it is sending, each with a number that is new whenever the lane is.
    pub lanes: Vec<(String, u64)>,
    /// It cannot send any more sources.
    pub lanes_full: bool,
    /// Somebody pressed MUTE ALL ROUTES here.
    pub mute_all: bool,
}

/// Reads what this version knows, and skips items from a newer one: a port with a new unit, a route with a new curve.
fn known_items<'de, D: Deserializer<'de>, T: DeserializeOwned>(deserializer: D) -> Result<Vec<T>, D::Error> {
    let items = Vec::<serde_json::Value>::deserialize(deserializer)?;
    Ok(items.into_iter().filter_map(|item| serde_json::from_value(item).ok()).collect())
}

/// The same for one value.
fn known<'de, D: Deserializer<'de>, T: DeserializeOwned>(deserializer: D) -> Result<Option<T>, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(deserializer)?).ok())
}

/// A name that can be drawn: one short line, without characters that turn the text around it.
pub(crate) fn plain_name(name: &str) -> String {
    let odd = |c: char| {
        c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    name.chars().filter(|c| !odd(*c)).take(40).collect::<String>().trim().to_owned()
}

impl Card {
    /// Repairs a card that another process wrote. Every link has to do this before it passes the card on.
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        for text in [&mut self.name, &mut self.synth, &mut self.version] {
            *text = plain_name(text);
        }
        for text in self.sources.iter_mut().flat_map(|s| [&mut s.group, &mut s.name]) {
            *text = plain_name(text);
        }
        for dest in &mut self.dests {
            (dest.group, dest.name) = (plain_name(&dest.group), plain_name(&dest.name));
            dest.max_depth = crate::math::sane(dest.max_depth).clamp(1e-6, 1e6);
        }
        // Nobody can speak for somebody else.
        self.routes.retain(|r| r.keeper() == Some(self.id));
        self.routes.truncate(crate::MAX_ROUTES);
        self.routes = self.routes.into_iter().map(Route::sanitized).collect();
        self.amounts.values_mut().for_each(|a| *a = crate::math::sane(*a));
        self
    }
}

/// What a plugin keeps in its saved state.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub(crate) struct Saved {
    pub(crate) format: u32,
    pub(crate) id: InstanceId,
    pub(crate) name: String,
    #[serde(deserialize_with = "known_items")]
    pub(crate) routes: Vec<Route>,
    pub(crate) amounts: BTreeMap<RouteId, f32>,
}

impl Saved {
    pub(crate) const FORMAT: u32 = 1;

    pub(crate) fn parse(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok().filter(|s: &Self| s.format == Self::FORMAT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_survive_text() {
        let id = InstanceId::random();
        assert_ne!(id, InstanceId::random());
        assert_eq!(id.to_string().parse(), Ok(id));
        assert_eq!(id.to_string().len(), 32);
    }

    #[test]
    fn a_route_is_kept_where_it_cannot_do_without() {
        let (a, b) = (InstanceId(1), InstanceId(2));
        let port = |instance| From::Port { instance, port: "lfo".into() };
        let to = |instance| To::Port { instance, port: "pitch".into() };
        assert_eq!(Route::new(port(a), to(b), 1.0).keeper(), Some(b));
        assert_eq!(Route::new(port(a), To::All(DestRole::Pitch), 1.0).keeper(), Some(a));
        assert_eq!(Route::new(From::All(SourceRole::Level), to(b), 1.0).keeper(), Some(b));
        assert_eq!(Route::new(From::All(SourceRole::Level), To::All(DestRole::Pitch), 1.0).keeper(), None);
    }

    #[test]
    fn saved_state_round_trips_and_rejects_nonsense() {
        let id = InstanceId::random();
        let route = Route::new(From::All(SourceRole::Lfo), To::Port { instance: id, port: "cutoff".into() }, 0.3);
        let saved = Saved {
            format: Saved::FORMAT,
            id,
            name: "VXT 1".into(),
            amounts: [(route.id, 0.5)].into(),
            routes: vec![route],
        };
        let text = serde_json::to_string(&saved).unwrap();
        assert_eq!(Saved::parse(&text), Some(saved));
        assert_eq!(Saved::parse("{}"), None);
        assert_eq!(Saved::parse(&text.replace("\"format\":1", "\"format\":99")), None);
    }

    /// Synths are updated one by one, so older ones have to live with newer ones.
    #[test]
    fn what_a_newer_version_added_is_skipped() {
        let dest = |id: &str, unit: &str, role: &str| {
            format!(
                r#"{{"id":"{id}","group":"G","name":"N","rate":"Audio","unit":"{unit}","max_depth":1.0,"role":{role},"new":1}}"#
            )
        };
        let id = InstanceId(7);
        let route = Route::new(From::All(SourceRole::Lfo), To::Port { instance: id, port: "a".into() }, 0.3);
        let good = serde_json::to_string(&route).unwrap();
        let odd = good.replace("Linear", "Wavy");
        assert_ne!(good, odd);
        let dests =
            [dest("a", "Octaves", r#""Cutoff""#), dest("b", "Furlongs", "null"), dest("c", "Gain", r#""Smell""#)];
        let source = r#"{"id":"s","group":"G","name":"N","rate":"Control","bipolar":true,"role":"Weather"}"#;
        let text = format!(
            r#"{{"id":"{id}","name":"X","synth":"X","version":"9","sources":[{source}],"dests":[{}],"routes":[{odd},{good}],
                "amounts":{{}},"listens":[],"lanes":[],"lanes_full":false,"mute_all":false,"mood":["fine"]}}"#,
            dests.join(",")
        );
        let card: Card = serde_json::from_str(&text).unwrap();
        assert_eq!(card.sources[0].role, None);
        let kept: Vec<_> = card.dests.iter().map(|d| (&*d.id, d.role)).collect();
        assert_eq!(kept, [("a", Some(DestRole::Cutoff)), ("c", None)]);
        assert_eq!(card.routes, std::slice::from_ref(&route));

        let saved = format!(r#"{{"format":1,"id":"{id}","name":"X","routes":[{odd},{good}],"amounts":{{}},"mood":1}}"#);
        assert_eq!(Saved::parse(&saved).unwrap().routes, [route]);
    }
}
