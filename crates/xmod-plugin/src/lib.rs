//! XMOD: the modulation centre of the Zerosize system, as a plugin. What it plays is in `zerosize-xmod-modules`; here are
//! the host, the project and the window.

pub mod params;
pub mod player;
pub mod seat;
pub mod shared;
pub mod ui;

use std::sync::Arc;

use nice_plug::{
    midi::{Channel, Key, VoiceID},
    prelude::*,
};
use zerosize_xmod::Note;
use zerosize_xmod_modules::Controller;

use params::XmodParams;
use player::{Player, Song};

/// The plugin.
#[derive(Default)]
pub struct Xmod {
    player: Player,
    /// What the host was told.
    latency: u32,
}

impl Xmod {
    /// The parameters, which hold everything that the window shows.
    #[must_use]
    pub const fn xmod_params(&self) -> &Arc<XmodParams> {
        self.player.params()
    }
}

/// Calls `play` with a host's note as ours. An end that is meant for all keys comes as one for each.
fn note<S>(event: &NoteEvent<S>, mut play: impl FnMut(Note)) {
    let frame = event.timing();
    match *event {
        NoteEvent::NoteOn { key, channel, velocity, .. } => {
            let channel = channel.number().unwrap_or(0);
            play(Note::On { frame, key: key.number_or_middle_c(), channel, velocity });
        }
        NoteEvent::NoteOff { key, channel, .. } | NoteEvent::Choke { key, channel, .. } => {
            let keys = key.number().map_or(0..=127, |key| key..=key);
            let channel = channel.number().unwrap_or(0);
            keys.for_each(|key| play(Note::Off { frame, key, channel }));
        }
        _ => {}
    }
}

/// What a host's event moves, and how far: from −1 to 1 for the pitch wheel, from 0 to 1 for the others. All channels
/// count as one.
fn control<S>(event: &NoteEvent<S>) -> Option<(Controller, f32)> {
    match *event {
        NoteEvent::MidiPitchBend { value, .. } => Some((Controller::Bend, 2.0 * value - 1.0)),
        NoteEvent::MidiChannelPressure { pressure, .. } => Some((Controller::Pressure, pressure)),
        NoteEvent::MidiCC { cc, value, .. } if cc < 128 => Some((Controller::Cc(cc), value)),
        _ => None,
    }
}

/// One of our notes for the host.
const fn event<S>(note: Note) -> NoteEvent<S> {
    let voice_id = VoiceID::Wildcard;
    match note {
        Note::On { frame: timing, key, channel, velocity } => {
            let (channel, key) = (Channel::Number(channel), Key::Number(key));
            NoteEvent::NoteOn { timing, voice_id, channel, key, velocity }
        }
        Note::Off { frame: timing, key, channel } => {
            let (channel, key) = (Channel::Number(channel), Key::Number(key));
            NoteEvent::NoteOff { timing, voice_id, channel, key, velocity: 0.0 }
        }
    }
}

impl Plugin for Xmod {
    const NAME: &'static str = "XMOD";
    const VENDOR: &'static str = "Zerosize Audio";
    const URL: &'static str = "https://github.com/zerosize-audio/mod";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: None,
        main_output_channels: Some(new_nonzero_u32(2)),
        // What FOLLOW hears.
        aux_input_ports: &[new_nonzero_u32(2)],
        names: PortNames { aux_inputs: &["Sidechain"], ..PortNames::const_default() },
        ..AudioIOLayout::const_default()
    }];
    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
    const MIDI_OUTPUT: MidiConfig = MidiConfig::Basic;
    const SAMPLE_ACCURATE_AUTOMATION: bool = true;

    type Editor = ui::Resizable;
    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.player.params().clone()
    }

    fn editor(&mut self, _executor: AsyncExecutor<Self>) -> Option<Self::Editor> {
        Some(ui::editor(self.player.params().clone()))
    }

    fn activate(
        &mut self,
        _layout: &AudioIOLayout,
        config: &BufferConfig,
        context: &mut impl ActivateContext<Self>,
    ) -> bool {
        let offline = config.process_mode == ProcessMode::Offline;
        self.player.start(config.sample_rate.into(), config.max_buffer_size as usize, offline);
        self.latency = self.player.wait();
        context.set_latency_samples(self.latency);
        true
    }

    fn reset(&mut self) {
        self.player.reset();
    }

    fn deactivate(&mut self) {
        self.player.stop();
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let wait = self.player.wait();
        if wait != self.latency {
            self.latency = wait;
            context.set_latency_samples(wait);
        }
        while let Some(event) = context.next_event() {
            note(&event, |note| self.player.note(note));
            if let Some((controller, value)) = control(&event) {
                self.player.control(event.timing(), controller, value);
            }
        }
        let transport = context.transport();
        let at = transport.pos_samples().filter(|_| transport.playing).map(|s| (s as f64, transport.pos_beats()));
        let signature = transport.time_sig_numerator.zip(transport.time_sig_denominator);
        let song = Song {
            at,
            tempo: transport.tempo.unwrap_or(120.0),
            bar: signature.map_or(4.0, |(n, d)| f64::from(n) * 4.0 / f64::from(d.max(1))),
        };
        let [left, right] = buffer.as_slice() else { return ProcessStatus::Error("needs stereo") };
        let side = aux.inputs.first_mut().and_then(|side| match side.as_slice() {
            [left, right] => Some([&**left, &**right]),
            _ => None,
        });
        if !self.player.process(song, side, [left, right]) {
            return ProcessStatus::Error("not activated");
        }
        for note in self.player.host_notes() {
            // There is room for far more notes than can come at once.
            context.try_send_event(event(note)).ok();
        }
        // Some hosts stop a plugin that is silent, and others would stand still with it.
        ProcessStatus::KeepAlive
    }
}

impl ClapPlugin for Xmod {
    const CLAP_ID: &'static str = "com.zerosize-audio.xmod";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("Modulators and sequencers for all Zerosize plugins");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::Instrument, ClapFeature::Stereo, ClapFeature::Utility];
}

impl Vst3Plugin for Xmod {
    const VST3_CLASS_ID: [u8; 16] = *b"ZerosizeXmodInst";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Instrument, Vst3SubCategory::Tools];
}

nice_export_clap!(Xmod);
nice_export_vst3!(Xmod);

/// The Audio Unit entry point, which wraps the CLAP one.
#[cfg(target_os = "macos")]
mod audio_unit {
    clap_wrapper::export_auv2!();
}
