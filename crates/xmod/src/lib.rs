//! Lets every synth modulate, and be modulated by, every other synth that is running.
//!
//! A synth implements [`Modulate`]: it lists its [ports](ports!) and renders a block with the offsets it is given. An
//! instance then has two halves. The [`Engine`] renders and moves to the audio thread; the [`Panel`] stays with the
//! plugin, connects ports and saves routes.
//!
//! ```
//! # use zerosize_xmod::{Clock, Engine, Format, Modulate, Panel, Studio, SynthInfo};
//! # fn plugin<MySynth: Modulate>(studio: &Studio, mut synth: MySynth, saved: Option<&str>) {
//! let (mut engine, panel): (Engine<MySynth>, Panel) =
//!     studio.join(&SynthInfo { name: "VXT", version: "1.0" }, saved);
//!
//! // When the host sets up audio:
//! engine.prepare(Format { host_rate: 48_000.0, engine_rate: 44_100.0, host_buffer: 512, engine_buffer: 32 });
//!
//! // On the audio thread:
//! let (mut left, mut right) = ([0.0; 32], [0.0; 32]);
//! let clock = Clock { song: 0.0, playing: true, tempo: 120.0 };
//! engine.render(&mut synth, clock, &[], [0.0; 4], [&mut left, &mut right]);
//!
//! // When the project is saved:
//! let state = panel.save();
//! # }
//! ```

#![forbid(unsafe_code)]

mod block;
mod builtin;
pub mod conformance;
mod engine;
mod input;
pub mod link;
mod loopback;
mod math;
mod notes;
mod output;
mod panel;
mod plan;
mod port;
mod route;
mod wait;

pub use block::ModBlock;
pub use engine::{Clock, Engine, Format, Note};
pub use loopback::Loopback;
pub use math::{Curve, Shape, soft_limit};
pub use notes::NoteRoute;
pub use panel::{ConnectError, MAX_LANES, MAX_ROUTES, Panel, RouteStatus, Studio, SynthInfo};
pub use plan::RouteState;
pub use port::{DestInfo, Fold, Modulate, PortId, Ports, Rate, Scope, Share, SourceInfo, Unit, Voice};
pub use route::{Address, Card, DestCard, Edit, InstanceId, Route, RouteId, SourceCard};
pub use wait::{LateInput, LateValue, Later, MAX_WAIT, Wait};
