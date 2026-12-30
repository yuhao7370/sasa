/// Simple And Stupid Audio for Rust, optimized for low latency.
pub mod backend;
pub use backend::{Backend, OutputDeviceId};

mod clip;
pub use clip::AudioClip;

mod mixer;

mod renderer;
pub use renderer::{Music, MusicParams, PlaySfxParams, Renderer, Sfx};

use crate::{backend::BackendSetup, mixer::MixerCommand};
use anyhow::{anyhow, Context, Result};
use std::{
    ops::{Add, Mul},
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};

fn buffer_is_full<E>(_: E) -> anyhow::Error {
    anyhow!("buffer is full")
}

#[derive(Clone, Copy, Default)]
pub struct Frame(pub f32, pub f32);
impl Frame {
    pub fn avg(&self) -> f32 {
        (self.0 + self.1) / 2.
    }

    pub fn interpolate(&self, other: &Self, f: f32) -> Self {
        Self(
            self.0 + (other.0 - self.0) * f,
            self.1 + (other.1 - self.1) * f,
        )
    }
}
impl Add for Frame {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self(self.0 + rhs.0, self.1 + rhs.1)
    }
}
impl Mul<f32> for Frame {
    type Output = Self;

    fn mul(self, rhs: f32) -> Self::Output {
        Self(self.0 * rhs, self.1 * rhs)
    }
}

const LATENCY_RECORD_NUM: usize = 64;

pub struct LatencyRecorder {
    records: [f32; LATENCY_RECORD_NUM],
    head: usize,
    sum: f32,
    full: bool,
    result: Arc<AtomicU32>,
}

impl LatencyRecorder {
    pub fn new(result: Arc<AtomicU32>) -> Self {
        Self {
            records: [0.; LATENCY_RECORD_NUM],
            head: 0,
            sum: 0.,
            full: false,
            result,
        }
    }

    pub fn push(&mut self, record: f32) {
        let place = &mut self.records[self.head];
        self.sum += record - *place;
        *place = record;
        self.head += 1;
        if self.head == LATENCY_RECORD_NUM {
            self.full = true;
            self.head = 0;
        }
        self.result.store(
            (self.sum
                / (if self.full {
                    LATENCY_RECORD_NUM
                } else {
                    self.head.max(1)
                }) as f32)
                .to_bits(),
            Ordering::Relaxed,
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryStatus {
    Ready,
    Recovering,
    Recovered,
}

pub struct AudioManager {
    backend: Box<dyn Backend>,
    latency: Arc<AtomicU32>,
    tx: mpsc::SyncSender<MixerCommand>,
    recovery_pending: bool,
    retry_after: Option<Instant>,
}

impl AudioManager {
    pub fn new(backend: impl Backend + 'static) -> Result<Self> {
        Self::new_box(Box::new(backend))
    }

    pub fn new_box(mut backend: Box<dyn Backend>) -> Result<Self> {
        let (tx, rx) = mpsc::sync_channel(16);
        let latency = Arc::default();
        let latency_rec = LatencyRecorder::new(Arc::clone(&latency));
        backend.setup(BackendSetup {
            mixer_rx: rx,
            latency_rec,
        })?;
        backend.start()?;
        Ok(Self {
            backend,
            latency,
            tx,
            recovery_pending: false,
            retry_after: None,
        })
    }

    pub fn create_sfx(&mut self, clip: AudioClip, buffer_size: Option<usize>) -> Result<Sfx> {
        let (sfx, sfx_renderer) = Sfx::new(clip, buffer_size);
        self.add_renderer(sfx_renderer)?;
        Ok(sfx)
    }

    pub fn create_music(&mut self, clip: AudioClip, settings: MusicParams) -> Result<Music> {
        let (music, music_renderer) = Music::new(clip, settings);
        self.add_renderer(music_renderer)?;
        Ok(music)
    }

    pub fn add_renderer(&mut self, renderer: impl Renderer + 'static) -> Result<()> {
        self.tx
            .try_send(MixerCommand::AddRenderer(Box::new(renderer)))
            .map_err(buffer_is_full)
            .context("add renderer")?;
        Ok(())
    }

    pub fn estimate_latency(&self) -> f32 {
        f32::from_bits(self.latency.load(Ordering::Relaxed))
    }

    /// Read the cached output identity after initialization or recovery.
    /// This never enumerates devices or calls into a stream that may be closing.
    pub fn output_device_id(&self) -> Option<&OutputDeviceId> {
        self.backend.output_device_id()
    }

    #[inline(always)]
    pub fn consume_broken(&self) -> bool {
        self.backend.consume_broken()
    }

    #[inline(always)]
    pub fn start(&mut self) -> Result<()> {
        self.backend.start()
    }

    pub fn recover_if_needed(&mut self) -> Result<()> {
        self.poll_recovery().map(|_| ())
    }

    /// Poll even while paused. Failed opens remain pending and retry at most twice a second.
    /// Errors describe an individual attempt, not a terminal playback failure.
    pub fn poll_recovery(&mut self) -> Result<RecoveryStatus> {
        if self.backend.is_suspended() {
            return Ok(RecoveryStatus::Recovering);
        }
        self.backend.update();
        self.recovery_pending |= self.consume_broken();
        if self.backend.is_closing() {
            return Ok(RecoveryStatus::Recovering);
        }
        if !self.recovery_pending {
            return Ok(RecoveryStatus::Ready);
        }
        if self
            .retry_after
            .is_some_and(|deadline| Instant::now() < deadline)
        {
            return Ok(RecoveryStatus::Recovering);
        }
        match self.backend.start() {
            Ok(()) => {
                self.recovery_pending = false;
                self.retry_after = None;
                Ok(RecoveryStatus::Recovered)
            }
            Err(error) => {
                self.retry_after = Some(Instant::now() + Duration::from_millis(500));
                Err(error)
            }
        }
    }
}
