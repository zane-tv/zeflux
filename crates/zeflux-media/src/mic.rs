//! Optional Live Microphone FFT Tap (`cpal` default input device).
//!
//! Feeds live microphone audio directly into the lock-free FFT PCM tap ringbuffer
//! so Zeflux's GPU visualizers react to external instruments, acoustic rooms, or voice.
//! **Safety guarantee:** Microphone audio is NEVER routed to the speaker output,
//! eliminating any possibility of acoustic feedback loops.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::SampleFormat;
use parking_lot::{Condvar, Mutex};
use ringbuf::traits::Producer;
use ringbuf::HeapProd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};
use tracing::{info, warn};

/// RAII wrapper that owns `HeapProd<f32>` inside the RT input callback with ZERO locks,
/// and seamlessly returns it to `return_slot` when the `cpal::Stream` is stopped/dropped.
struct MicTapProducerGuard {
    prod: Option<HeapProd<f32>>,
    return_slot: Arc<Mutex<Option<HeapProd<f32>>>>,
}

impl MicTapProducerGuard {
    #[inline]
    fn push_slice(&mut self, samples: &[f32]) {
        if let Some(p) = self.prod.as_mut() {
            let _ = p.push_slice(samples);
        }
    }
}

impl Drop for MicTapProducerGuard {
    fn drop(&mut self) {
        if let Some(prod) = self.prod.take() {
            *self.return_slot.lock() = Some(prod);
        }
    }
}

struct MicSession {
    stop_signal: Arc<(Mutex<bool>, Condvar)>,
    handle: Option<JoinHandle<()>>,
}

impl MicSession {
    fn shutdown(mut self) {
        {
            let (lock, cvar) = &*self.stop_signal;
            *lock.lock() = true;
            cvar.notify_all();
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// Toggleable live microphone input tap (`Send + Sync`) feeding `FftWorker` directly.
pub struct MicInputTap {
    active: Arc<AtomicBool>,
    target_sample_rate: u32,
    return_slot: Arc<Mutex<Option<HeapProd<f32>>>>,
    session: Mutex<Option<MicSession>>,
}

impl MicInputTap {
    pub fn new(
        mic_tap_prod: HeapProd<f32>,
        active: Arc<AtomicBool>,
        target_sample_rate: u32,
    ) -> Self {
        Self {
            active,
            target_sample_rate: target_sample_rate.max(8_000),
            return_slot: Arc::new(Mutex::new(Some(mic_tap_prod))),
            session: Mutex::new(None),
        }
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    /// Toggle microphone FFT capture on/off. Returns the resulting active state.
    pub fn toggle(&self) -> bool {
        if self.is_active() {
            self.stop();
            false
        } else {
            self.start()
        }
    }

    /// Start capturing from the system default input device. Returns `true` on success.
    pub fn start(&self) -> bool {
        let mut guard = self.session.lock();
        if guard.is_some() {
            self.active.store(true, Ordering::Release);
            return true;
        }

        let Some(prod) = self.return_slot.lock().take() else {
            warn!("mic tap producer slot busy");
            return false;
        };

        let stop_signal = Arc::new((Mutex::new(false), Condvar::new()));
        let stop_thread = Arc::clone(&stop_signal);
        let return_slot = Arc::clone(&self.return_slot);
        let target_sr = self.target_sample_rate;
        let (init_tx, init_rx) = mpsc::sync_channel::<bool>(1);

        let spawn_res = thread::Builder::new()
            .name("zeflux-mic-host".into())
            .spawn(move || {
                let host = cpal::default_host();
                let Some(device) = host.default_input_device() else {
                    warn!("no default audio input device available for mic FFT tap");
                    *return_slot.lock() = Some(prod);
                    let _ = init_tx.send(false);
                    return;
                };

                let config = match device.default_input_config() {
                    Ok(c) => c,
                    Err(e) => {
                        warn!(error = %e, "failed to read default mic input config");
                        *return_slot.lock() = Some(prod);
                        let _ = init_tx.send(false);
                        return;
                    }
                };

                let mut tap_guard = MicTapProducerGuard {
                    prod: Some(prod),
                    return_slot: Arc::clone(&return_slot),
                };

                let channels = config.channels() as usize;
                let in_sr = config.sample_rate().0.max(8000);
                let resample_ratio = in_sr as f64 / target_sr as f64;
                let mut frac_pos = 0.0f64;

                let err_fn = |err| {
                    warn!(error = %err, "cpal mic input stream error");
                };

                let stream_config = config.config();
                let stream_res = match config.sample_format() {
                    SampleFormat::F32 => device.build_input_stream(
                        &stream_config,
                        move |data: &[f32], _: &cpal::InputCallbackInfo| {
                            push_downmixed_mono(
                                data.len() / channels.max(1),
                                |frame| {
                                    let base = frame * channels.max(1);
                                    let mut sum = 0.0f32;
                                    for c in 0..channels.max(1) {
                                        sum += data[base + c];
                                    }
                                    sum / channels.max(1) as f32
                                },
                                resample_ratio,
                                &mut frac_pos,
                                &mut tap_guard,
                            );
                        },
                        err_fn,
                        None,
                    ),
                    SampleFormat::I16 => device.build_input_stream(
                        &stream_config,
                        move |data: &[i16], _: &cpal::InputCallbackInfo| {
                            push_downmixed_mono(
                                data.len() / channels.max(1),
                                |frame| {
                                    let base = frame * channels.max(1);
                                    let mut sum = 0.0f32;
                                    for c in 0..channels.max(1) {
                                        sum += data[base + c] as f32 / i16::MAX as f32;
                                    }
                                    sum / channels.max(1) as f32
                                },
                                resample_ratio,
                                &mut frac_pos,
                                &mut tap_guard,
                            );
                        },
                        err_fn,
                        None,
                    ),
                    SampleFormat::U16 => device.build_input_stream(
                        &stream_config,
                        move |data: &[u16], _: &cpal::InputCallbackInfo| {
                            push_downmixed_mono(
                                data.len() / channels.max(1),
                                |frame| {
                                    let base = frame * channels.max(1);
                                    let mut sum = 0.0f32;
                                    for c in 0..channels.max(1) {
                                        sum += (data[base + c] as f32 / u16::MAX as f32) * 2.0 - 1.0;
                                    }
                                    sum / channels.max(1) as f32
                                },
                                resample_ratio,
                                &mut frac_pos,
                                &mut tap_guard,
                            );
                        },
                        err_fn,
                        None,
                    ),
                    other => {
                        warn!(format = ?other, "unsupported mic input sample format");
                        drop(tap_guard);
                        let _ = init_tx.send(false);
                        return;
                    }
                };

                match stream_res {
                    Ok(stream) => match stream.play() {
                        Ok(()) => {
                            info!(sample_rate = in_sr, channels, "live mic FFT tap started");
                            let _ = init_tx.send(true);
                            // Park at 0% CPU keeping `cpal::Stream` on its owning thread until `stop()`
                            let (lock, cvar) = &*stop_thread;
                            let mut stopped = lock.lock();
                            while !*stopped {
                                cvar.wait(&mut stopped);
                            }
                            drop(stream);
                        }
                        Err(e) => {
                            warn!(error = %e, "failed to start mic input stream");
                            drop(stream);
                            let _ = init_tx.send(false);
                        }
                    },
                    Err(e) => {
                        warn!(error = %e, "failed to open mic input stream");
                        let _ = init_tx.send(false);
                    }
                }
            });

        let Ok(handle) = spawn_res else {
            return false;
        };

        let started = init_rx.recv().unwrap_or(false);
        if started {
            *guard = Some(MicSession {
                stop_signal,
                handle: Some(handle),
            });
            self.active.store(true, Ordering::Release);
            true
        } else {
            let _ = handle.join();
            false
        }
    }

    /// Stop microphone capture and immediately release OS audio input hardware.
    pub fn stop(&self) {
        self.active.store(false, Ordering::Release);
        let session = self.session.lock().take();
        if let Some(s) = session {
            s.shutdown();
            info!("live mic FFT tap stopped");
        }
    }
}

impl Drop for MicInputTap {
    fn drop(&mut self) {
        self.stop();
    }
}

#[inline]
fn push_downmixed_mono<F>(
    frames: usize,
    sample_at: F,
    resample_ratio: f64,
    frac_pos: &mut f64,
    tap: &mut MicTapProducerGuard,
) where
    F: Fn(usize) -> f32,
{
    if frames == 0 {
        return;
    }
    let mut chunk = [0.0f32; 256];
    let mut len = 0usize;

    if (resample_ratio - 1.0).abs() < 1e-4 {
        for i in 0..frames {
            chunk[len] = sample_at(i).clamp(-1.0, 1.0);
            len += 1;
            if len == chunk.len() {
                tap.push_slice(&chunk);
                len = 0;
            }
        }
    } else {
        while (*frac_pos as usize) < frames {
            let idx = *frac_pos as usize;
            let next = (idx + 1).min(frames - 1);
            let frac = (*frac_pos - idx as f64) as f32;
            let s0 = sample_at(idx);
            let s1 = sample_at(next);
            chunk[len] = (s0 + (s1 - s0) * frac).clamp(-1.0, 1.0);
            len += 1;
            if len == chunk.len() {
                tap.push_slice(&chunk);
                len = 0;
            }
            *frac_pos += resample_ratio;
        }
        *frac_pos -= frames as f64;
    }

    if len > 0 {
        tap.push_slice(&chunk[..len]);
    }
}
