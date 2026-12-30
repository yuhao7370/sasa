#[cfg(feature = "cpal")]
pub mod cpal;

#[cfg(feature = "oboe")]
pub mod oboe;

#[cfg(feature = "ohos")]
pub mod ohos;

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

/// Identity reported by the backend when it opened the output stream.
/// Some backends expose a logical default rather than a physical endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputDeviceId {
    #[cfg(feature = "cpal")]
    Cpal(::cpal::DeviceId),
    #[cfg(feature = "oboe")]
    Oboe(i32),
}

pub trait Backend {
    fn setup(&mut self, setup: BackendSetup) -> Result<()>;
    fn start(&mut self) -> Result<()>;
    fn consume_broken(&self) -> bool;

    fn output_device_id(&self) -> Option<&OutputDeviceId> {
        None
    }

    /// Service non-realtime diagnostics on the manager's owning thread.
    fn update(&mut self) {}

    /// The host has asked to stop output. Keep recovery pending until it returns.
    fn is_suspended(&self) -> bool {
        false
    }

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
