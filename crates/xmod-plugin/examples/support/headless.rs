//! The plugin without a host: parameters that change when they are set, and an audio thread that runs when it is told to.

use std::sync::Arc;

use nice_plug::{
    context::{
        PluginApi,
        gui::{GuiContext, GuiContextInner},
    },
    prelude::{ParamPtr, PluginState},
};
use xmod::{
    params::XmodParams,
    player::{Player, Song},
    seat::use_studio,
};
use zerosize_xmod::{Note, Studio};

pub const RATE: f64 = 48_000.0;
/// The length of a block.
pub const BLOCK: usize = 400;

/// A drum on each beat and something high between them, for what listens to the sidechain.
pub fn drums(frame: usize) -> f32 {
    let t = |every: usize| (frame % every) as f32 / RATE as f32;
    let (low, high) = (t(24_000), t(12_000));
    0.7 * (-low * 14.0).exp() * (low * 345.0).sin() + 0.1 * (-high * 60.0).exp() * (high * 41_000.0).sin()
}

/// A host that accepts every change.
struct Host;

impl GuiContextInner for Host {
    fn plugin_api(&self) -> PluginApi {
        PluginApi::Clap
    }

    unsafe fn raw_begin_set_parameter(&self, _param: ParamPtr) {}

    unsafe fn raw_set_parameter_normalized(&self, param: ParamPtr, normalized: f32) {
        // SAFETY: the parameter belongs to the `XmodParams` that the caller holds.
        unsafe { param._internal_set_normalized_value(normalized) };
    }

    unsafe fn raw_end_set_parameter(&self, _param: ParamPtr) {}

    fn get_state(&self) -> PluginState {
        unimplemented!("the editor does not ask for it")
    }

    fn set_state(&self, _state: PluginState) {
        unimplemented!("the editor does not ask for it")
    }

    fn request_restart(&self) {}
}

pub struct Rig {
    pub player: Player,
    pub gui: GuiContext,
    /// Of the song.
    pub frame: usize,
    pub playing: bool,
}

#[allow(dead_code, reason = "each user takes a part of this module")]
impl Rig {
    /// A plugin that is alone, or with others that the process has.
    pub fn new(studio: fn() -> Studio) -> Self {
        use_studio(studio);
        let mut player = Player::default();
        player.start(RATE, BLOCK, false);
        Self { player, gui: GuiContext::new(Arc::new(Host)), frame: 0, playing: true }
    }

    pub fn params(&self) -> &Arc<XmodParams> {
        self.player.params()
    }

    /// Presses keys, or lets go of them.
    pub fn keys(&mut self, keys: &[u8], down: bool) {
        for &key in keys {
            self.player.note(if down {
                Note::On { frame: 0, key, channel: 0, velocity: 0.8 }
            } else {
                Note::Off { frame: 0, key, channel: 0 }
            });
        }
    }

    /// Plays some blocks at 120 beats per minute.
    pub fn run(&mut self, blocks: usize) {
        for _ in 0..blocks {
            let (mut left, mut right) = ([0.0; BLOCK], [0.0; BLOCK]);
            let side: [f32; BLOCK] = std::array::from_fn(|i| drums(self.frame + i));
            let at = self.playing.then_some((self.frame as f64, None));
            let song = Song { at, tempo: 120.0, bar: 4.0 };
            assert!(self.player.process(song, Some([&side, &side]), [&mut left, &mut right]));
            if self.playing {
                self.frame += BLOCK;
            }
        }
    }
}
