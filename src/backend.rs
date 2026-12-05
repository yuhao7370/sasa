#[cfg(feature = "cpal")]
pub mod cpal;

#[cfg(feature = "oboe")]
pub mod oboe;

#[cfg(feature = "ohos")]
pub mod ohos;

#[cfg(all(feature = "webaudio", target_arch = "wasm32"))]
pub mod webaudio;

use std::sync::mpsc;

use crate::{
    mixer::{Mixer, MixerCommand},
    LatencyRecorder,
};
use anyhow::Result;

pub struct BackendSetup {
    pub(crate) mixer_rx: mpsc::Receiver<MixerCommand>,
    pub(crate) latency_rec: LatencyRecorder,
}

pub trait Backend {
    fn setup(&mut self, setup: BackendSetup) -> Result<()>;
    fn start(&mut self) -> Result<()>;
    fn consume_broken(&self) -> bool;

    /// Service non-realtime diagnostics on the manager's owning thread.
    fn update(&mut self) {}

    /// A disconnected stream may still be closing on its backend's error thread.
    fn is_closing(&self) -> bool {
        false
    }
}

struct State {
    pub mixer: Mixer,
    pub recorder: LatencyRecorder,
}

impl From<BackendSetup> for State {
    fn from(value: BackendSetup) -> Self {
        Self {
            mixer: Mixer::new(0, value.mixer_rx),
            recorder: value.latency_rec,
        }
    }
}
