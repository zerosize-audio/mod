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
use zerosize_xmod::Studio;

pub const RATE: f64 = 48_000.0;
/// The length of a block.
pub const BLOCK: usize = 400;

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

    /// Plays some blocks at 120 beats per minute.
    pub fn run(&mut self, blocks: usize) {
        for _ in 0..blocks {
            let (mut left, mut right) = ([0.0; BLOCK], [0.0; BLOCK]);
            let at = self.playing.then_some((self.frame as f64, None));
            assert!(self.player.process(Song { at, tempo: 120.0, bar: 4.0 }, [&mut left, &mut right]));
            if self.playing {
                self.frame += BLOCK;
            }
        }
    }
}
