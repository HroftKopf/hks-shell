//! Bounded asynchronous GPU timestamps. No blocking waits on the render path.
use std::sync::mpsc::{self, Receiver, TryRecvError};
const SLOTS: usize = 4;
const BYTES: u64 = 32;
struct Slot {
    query: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
    pending: Option<Receiver<bool>>,
    effect: bool,
}
pub struct GpuProfile {
    slots: Vec<Slot>,
    period: f64,
    skipped: u64,
}
impl GpuProfile {
    pub fn features(adapter: &wgpu::Adapter) -> wgpu::Features {
        let needed =
            wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        if std::env::var_os("HKS_GPU_PROFILE").is_none() {
            return wgpu::Features::empty();
        }
        if adapter.features().contains(needed) {
            needed
        } else {
            eprintln!("[gpu] encoder timestamps unsupported; disabled");
            wgpu::Features::empty()
        }
    }
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        if !device
            .features()
            .contains(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS)
        {
            return None;
        }
        let period = queue.get_timestamp_period() as f64;
        if !period.is_finite() || period <= 0.0 {
            return None;
        }
        let slots = (0..SLOTS)
            .map(|_| Slot {
                query: device.create_query_set(&wgpu::QuerySetDescriptor {
                    label: Some("launcher GPU timestamps"),
                    ty: wgpu::QueryType::Timestamp,
                    count: 4,
                }),
                resolve: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("timestamp resolve"),
                    size: BYTES,
                    usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                }),
                readback: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("timestamp readback"),
                    size: BYTES,
                    usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
                pending: None,
                effect: false,
            })
            .collect();
        eprintln!("[gpu] enabled; timestamp period {period:.3} ns; {SLOTS} async slots");
        Some(Self {
            slots,
            period,
            skipped: 0,
        })
    }
    pub fn collect(&mut self, device: &wgpu::Device) {
        if self.slots.iter().all(|slot| slot.pending.is_none()) {
            return;
        }
        let _ = device.poll(wgpu::PollType::Poll);
        for slot in &mut self.slots {
            let Some(rx) = slot.pending.as_ref() else {
                continue;
            };
            match rx.try_recv() {
                Ok(true) => {
                    let view = match slot.readback.slice(..).get_mapped_range() {
                        Ok(view) => view,
                        Err(err) => {
                            eprintln!("[gpu] timestamp readback unavailable: {err:?}");
                            slot.readback.unmap();
                            slot.pending = None;
                            continue;
                        }
                    };
                    let mut ticks = [0u64; 4];
                    for (dst, bytes) in ticks.iter_mut().zip(view.chunks_exact(8)) {
                        *dst = u64::from_ne_bytes(bytes.try_into().expect("timestamp size"));
                    }
                    drop(view);
                    slot.readback.unmap();
                    slot.pending = None;
                    if let Some(ms) = elapsed_ms(ticks[0], ticks[1], self.period) {
                        crate::perf::gpu_sample(0, ms);
                    }
                    if slot.effect {
                        if let Some(ms) = elapsed_ms(ticks[2], ticks[3], self.period) {
                            crate::perf::gpu_sample(1, ms);
                        }
                    }
                    if let Some(ms) = elapsed_ms(
                        ticks[0],
                        ticks[if slot.effect { 3 } else { 1 }],
                        self.period,
                    ) {
                        crate::perf::gpu_sample(if slot.effect { 3 } else { 2 }, ms);
                    }
                }
                Ok(false) | Err(TryRecvError::Disconnected) => {
                    slot.pending = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
    }
    pub fn begin(&mut self, effect: bool) -> Option<usize> {
        let Some(i) = self.slots.iter().position(|s| s.pending.is_none()) else {
            self.skipped += 1;
            return None;
        };
        self.slots[i].effect = effect;
        Some(i)
    }
    pub fn stamp(&self, encoder: &mut wgpu::CommandEncoder, slot: usize, index: u32) {
        encoder.write_timestamp(&self.slots[slot].query, index);
    }
    pub fn resolve(&self, encoder: &mut wgpu::CommandEncoder, i: usize) {
        let s = &self.slots[i];
        let count = if s.effect { 4 } else { 2 };
        encoder.resolve_query_set(&s.query, 0..count, &s.resolve, 0);
        encoder.copy_buffer_to_buffer(&s.resolve, 0, &s.readback, 0, u64::from(count) * 8);
    }
    pub fn submitted(&mut self, i: usize) {
        let s = &mut self.slots[i];
        let (tx, rx) = mpsc::channel();
        s.readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = tx.send(result.is_ok());
            });
        s.pending = Some(rx);
    }
}
impl Drop for GpuProfile {
    fn drop(&mut self) {
        if self.skipped > 0 {
            eprintln!(
                "[gpu] skipped {} samples (readback ring busy)",
                self.skipped
            );
        }
    }
}
fn elapsed_ms(start: u64, end: u64, period: f64) -> Option<f64> {
    end.checked_sub(start)
        .map(|d| d as f64 * period / 1_000_000.0)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn units_and_reset() {
        assert_eq!(elapsed_ms(100, 500100, 2.0), Some(1.0));
        assert_eq!(elapsed_ms(5, 2, 1.0), None);
    }
}
