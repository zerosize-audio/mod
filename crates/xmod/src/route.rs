//! Instances and the routes between them. This is what a synth saves, and what synths tell each other.

use std::{collections::BTreeMap, fmt, str::FromStr, sync::Arc};

use serde::{
    Deserialize, Deserializer, Serialize,
    de::{DeserializeOwned, Error as _},
};
use serde_json::Value;

use crate::{Curve, DestInfo, Rate, SourceInfo, Unit};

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

/// One source or destination of one synth.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Address {
    /// The synth.
    pub instance: InstanceId,
    /// The port's id.
    pub port: String,
}

/// One connection. The synth that receives stores it.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Route {
    /// Identifies the route in edits.
    pub id: RouteId,
    /// Where it starts.
    pub from: Address,
    /// Where it ends.
    pub to: Address,
    /// Offset in the destination's unit when the source is at 1.
    pub depth: f32,
    /// Shape of the source.
    pub curve: Curve,
    /// Silent, but not forgotten.
    pub muted: bool,
    /// Whatever a newer version has added. It is kept, so that an older synth loses nothing of a route that it stores.
    #[serde(flatten)]
    pub more: BTreeMap<String, Value>,
}

impl Route {
    /// A plain route with a new id.
    #[must_use]
    pub fn new(from: Address, to: Address, depth: f32) -> Self {
        Self { id: RouteId::random(), from, to, depth, curve: Curve::default(), muted: false, more: BTreeMap::new() }
    }

    /// Makes the route belong to a copy of the synth that kept it.
    pub(crate) fn moved(mut self, original: InstanceId, copy: InstanceId) -> Self {
        self.id = RouteId::random();
        for end in [&mut self.from, &mut self.to] {
            if end.instance == original {
                end.instance = copy;
            }
        }
        self
    }

    /// Edits come from other plugins: replace what is not a usable number.
    pub(crate) fn sanitized(mut self) -> Self {
        self.depth = crate::math::sane(self.depth);
        self
    }
}

/// A change that one synth asks another to make.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Edit {
    /// Add this route, or replace the one with the same id.
    Put(Route),
    /// Remove a route.
    Remove(RouteId),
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
}

impl std::convert::From<&SourceInfo> for SourceCard {
    fn from(i: &SourceInfo) -> Self {
        Self { id: i.id.0.into(), group: i.group.into(), name: i.name.into(), rate: i.rate, bipolar: i.bipolar }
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
    /// What it sends. This hardly ever changes while the synth runs, so all copies of the card share it.
    #[serde(default, deserialize_with = "known_ports")]
    pub sources: Arc<[SourceCard]>,
    /// What it accepts.
    #[serde(default, deserialize_with = "known_ports")]
    pub dests: Arc<[DestCard]>,
    /// The routes it stores.
    #[serde(default, deserialize_with = "known_items")]
    pub routes: Vec<Route>,
    /// The sources of others that it listens to.
    #[serde(default, deserialize_with = "known_items")]
    pub listens: Vec<(InstanceId, String)>,
    /// The sources it is sending, each with a number that is new whenever the lane is.
    #[serde(default, deserialize_with = "known_items")]
    pub lanes: Vec<(String, u64)>,
    /// It cannot send any more sources.
    #[serde(default)]
    pub lanes_full: bool,
    /// Somebody pressed MUTE ALL ROUTES here.
    #[serde(default)]
    pub mute_all: bool,
    /// Host frames by which it delays its own input, so that its routes arrive on time.
    #[serde(default)]
    pub wait: u32,
    /// The wait that its own routes from outside a loop ask for.
    #[serde(default)]
    pub needs: u32,
}

/// Reads what this version knows, and skips items from a newer one: a port with a new unit, a route with a new curve.
fn known_items<'de, D: Deserializer<'de>, T: DeserializeOwned>(deserializer: D) -> Result<Vec<T>, D::Error> {
    let items = Vec::<Value>::deserialize(deserializer)?;
    Ok(items.into_iter().filter_map(|item| serde_json::from_value(item).ok()).collect())
}

fn known_ports<'de, D: Deserializer<'de>, T: DeserializeOwned>(deserializer: D) -> Result<Arc<[T]>, D::Error> {
    known_items(deserializer).map(Into::into)
}

/// A name that can be drawn: one short line, without characters that turn the text around it.
#[must_use]
pub fn plain_name(name: &str) -> String {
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
        for text in Arc::make_mut(&mut self.sources).iter_mut().flat_map(|s| [&mut s.group, &mut s.name]) {
            *text = plain_name(text);
        }
        for dest in Arc::make_mut(&mut self.dests) {
            (dest.group, dest.name) = (plain_name(&dest.group), plain_name(&dest.name));
            dest.max_depth = crate::math::sane(dest.max_depth).clamp(1e-6, 1e6);
        }
        // Nobody can speak for somebody else.
        self.routes.retain(|r| r.to.instance == self.id);
        self.routes.truncate(crate::MAX_ROUTES);
        self.routes = self.routes.into_iter().map(Route::sanitized).collect();
        self.wait = self.wait.min(crate::MAX_WAIT);
        self.needs = self.needs.min(crate::MAX_WAIT);
        self
    }
}

/// What a plugin keeps in its saved state.
///
/// Projects live longer than plugins, and an older plugin may open a newer project. What it does not know, it keeps and
/// saves again. For the same reason [`FORMAT`](Self::FORMAT) never changes: new things are added, old ones stay.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub(crate) struct Saved {
    pub(crate) format: u32,
    pub(crate) id: InstanceId,
    pub(crate) name: String,
    pub(crate) routes: Vec<Kept>,
    #[serde(flatten)]
    pub(crate) more: BTreeMap<String, Value>,
}

/// A route in a saved state.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum Kept {
    Known(Route),
    /// From a newer version, with a curve that this one does not have. It moves nothing here.
    Unknown(Value),
}

/// What a synth keeps for a newer version of itself.
#[derive(Clone, Default, Debug)]
pub(crate) struct Newer {
    routes: Vec<Value>,
    more: BTreeMap<String, Value>,
}

impl Saved {
    pub(crate) const FORMAT: u32 = 1;

    pub(crate) fn parse(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok().filter(|s: &Self| s.format == Self::FORMAT)
    }

    pub(crate) fn new(id: InstanceId, name: String, routes: Vec<Route>, newer: Newer) -> Self {
        let routes = routes.into_iter().map(Kept::Known).chain(newer.routes.into_iter().map(Kept::Unknown));
        Self { format: Self::FORMAT, id, name, routes: routes.collect(), more: newer.more }
    }

    /// The routes that end at `id`, and what this version does not know. If `id` is not the one that was saved, this is
    /// a copy, and its routes become the copy's own.
    pub(crate) fn split(self, id: InstanceId) -> (Vec<Route>, Newer) {
        let (mut known, mut newer) = (Vec::new(), Newer { routes: Vec::new(), more: self.more });
        for route in self.routes.into_iter().take(crate::MAX_ROUTES) {
            match route {
                Kept::Known(route) if self.id == id => known.push(route.sanitized()),
                Kept::Known(route) => known.push(route.sanitized().moved(self.id, id)),
                Kept::Unknown(mut route) if route.is_object() => {
                    if self.id != id {
                        for end in ["/from/instance", "/to/instance"] {
                            if let Some(end) = route.pointer_mut(end).filter(|end| **end == self.id.to_string()) {
                                *end = id.to_string().into();
                            }
                        }
                        route["id"] = RouteId::random().to_string().into();
                    }
                    newer.routes.push(route);
                }
                Kept::Unknown(_) => {}
            }
        }
        known.retain(|r| r.to.instance == id);
        (known, newer)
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
    fn saved_state_round_trips_and_rejects_nonsense() {
        let id = InstanceId::random();
        let end = |port: &str| Address { instance: id, port: port.into() };
        let route = Route::new(end("lfo"), end("cutoff"), 0.3);
        let saved = Saved::new(id, "VXT 1".into(), vec![route], Newer::default());
        let text = serde_json::to_string(&saved).unwrap();
        assert_eq!(Saved::parse(&text), Some(saved));
        assert_eq!(Saved::parse("{}"), None);
        assert_eq!(Saved::parse(&text.replace("\"format\":1", "\"format\":99")), None);
    }

    /// Synths are updated one by one, so older ones have to live with newer ones.
    #[test]
    fn what_a_newer_version_added_is_skipped() {
        let dest = |id: &str, unit: &str| {
            format!(r#"{{"id":"{id}","group":"G","name":"N","rate":"Audio","unit":"{unit}","max_depth":1.0,"new":1}}"#)
        };
        let id = InstanceId(7);
        let end = |port: &str| Address { instance: id, port: port.into() };
        let route = Route::new(end("s"), end("a"), 0.3);
        let good = serde_json::to_string(&route).unwrap();
        let odd = good.replace("Linear", "Wavy");
        assert_ne!(good, odd);
        let dests = [dest("a", "Octaves"), dest("b", "Furlongs"), dest("c", "Gain")];
        let source = r#"{"id":"s","group":"G","name":"N","rate":"Control","bipolar":true,"new":1}"#;
        let text = format!(
            r#"{{"id":"{id}","name":"X","synth":"X","version":"9","sources":[{source}],"dests":[{}],"routes":[{odd},{good}],
                "listens":[],"lanes":[],"lanes_full":false,"mute_all":false,"mood":["fine"]}}"#,
            dests.join(",")
        );
        let card: Card = serde_json::from_str(&text).unwrap();
        assert_eq!(card.sources.len(), 1);
        let kept: Vec<_> = card.dests.iter().map(|d| &*d.id).collect();
        assert_eq!(kept, ["a", "c"]);
        assert_eq!(card.routes, std::slice::from_ref(&route));

        let saved = format!(r#"{{"format":1,"id":"{id}","name":"X","routes":[{odd},{good}],"mood":1}}"#);
        let (known, newer) = Saved::parse(&saved).unwrap().split(id);
        assert_eq!(known, [route]);
        // Nothing is lost when the older synth saves the project again.
        let again = serde_json::to_string(&Saved::new(id, "X".into(), known, newer)).unwrap();
        let sorted = saved.replace(&format!("{odd},{good}"), &format!("{good},{odd}"));
        let value = |text: &str| serde_json::from_str::<Value>(text).unwrap();
        assert_eq!(value(&again), value(&sorted));
    }

    #[test]
    fn a_copy_takes_routes_along_that_it_does_not_understand() {
        let (original, copy) = (InstanceId(7), InstanceId(8));
        let end = |id| Address { instance: id, port: "p".into() };
        let route = serde_json::to_string(&Route::new(end(original), end(original), 0.3)).unwrap();
        let odd = route.replace("Linear", "Wavy");
        let saved = format!(r#"{{"format":1,"id":"{original}","name":"X","routes":[{odd},7]}}"#);
        let (known, newer) = Saved::parse(&saved).unwrap().split(copy);
        assert_eq!((known.len(), newer.routes.len()), (0, 1));
        assert_eq!(newer.routes[0]["from"]["instance"], copy.to_string());
        assert_eq!(newer.routes[0]["to"]["instance"], copy.to_string());
        assert!(!odd.contains(newer.routes[0]["id"].as_str().unwrap()));
        assert_eq!(newer.routes[0]["curve"]["shape"], "Wavy");
    }

    /// A newer synth edits a route that an older one stores, and the other way round.
    #[test]
    fn a_route_keeps_what_a_newer_version_added() {
        let end = |port: &str| Address { instance: InstanceId(7), port: port.into() };
        let text = serde_json::to_string(&Edit::Put(Route::new(end("a"), end("b"), 0.3))).unwrap();
        let newer = text.replace("\"muted\":false", "\"muted\":false,\"lag\":{\"ms\":[1,2.5]}");
        assert_ne!(text, newer);
        let Edit::Put(route) = serde_json::from_str(&newer).unwrap() else { panic!() };
        assert_eq!(serde_json::to_string(&Edit::Put(route.sanitized())).unwrap(), newer);
    }

    /// Whatever a future version drops or changes, the rest of its card stays readable.
    #[test]
    fn a_card_needs_only_an_id_and_names() {
        let text = r#"{"id":"07","name":"X","synth":"X","version":"9","listens":[["07","a"],["07","b",1],{"new":1}],
            "lanes":[["a",5],["b",6,"voice"]]}"#;
        let card: Card = serde_json::from_str(text).unwrap();
        assert_eq!(card.listens, [(InstanceId(7), "a".to_owned())]);
        assert_eq!(card.lanes, [("a".to_owned(), 5)]);
        assert!(card.sources.is_empty() && card.routes.is_empty());
    }
}
