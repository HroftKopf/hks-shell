//! Audio probes, alert sounds and lifetime of the microphone level meter.
use std::{
    io::{Read, Write},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
};
pub(super) const INTERNAL_SOUND_PROPERTY: &str = "hks-shell.internal-sound";
pub(super) const ALERT_STREAM: &str = "hks-shell.alert-preview";
pub(super) const CHANNEL_TEST_STREAM: &str = "hks-shell.channel-test";

pub(super) struct Meter(Child);
impl Drop for Meter {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
pub(super) fn meter(name: &str, peak: Arc<AtomicU8>) -> Result<Meter, String> {
    let mut child = Command::new("parec")
        .args([
            "--raw",
            "--format=s16le",
            "--rate=8000",
            "--channels=1",
            "--latency-msec=40",
            "--device",
            name,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut pipe = child.stdout.take().ok_or("Microphone stream unavailable")?;
    std::thread::spawn(move || {
        let mut buf = [0u8; 640];
        while pipe.read_exact(&mut buf).is_ok() {
            let max = buf
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| i16::from_le_bytes([p[0], p[1]]).unsigned_abs() as u32)
                .max()
                .unwrap_or(0);
            peak.store((max * 100 / 32768).min(100) as u8, Ordering::Relaxed);
        }
        peak.store(0, Ordering::Relaxed);
    });
    Ok(Meter(child))
}
// A short, quiet stereo probe, routed explicitly to the selected sink.
// It does not alter system volume, mute or balance.
pub(super) fn play_channel(name: String, right: bool) -> Result<(), String> {
    let mut child = Command::new("timeout")
        .args([
            "--kill-after=1s",
            "2s",
            "pacat",
            "--playback",
            "--raw",
            "--format=s16le",
            "--rate=22050",
            "--channels=2",
            "--channel-map=front-left,front-right",
            "--volume=32768",
            "--stream-name",
            CHANNEL_TEST_STREAM,
            "--property",
            &format!("{INTERNAL_SOUND_PROPERTY}=1"),
            "--device",
            &name,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        if let Some(mut stdin) = child.stdin.take() {
            let mut bytes = Vec::with_capacity(22050);
            for i in 0..5512 {
                let t = i as f32 / 22050.0;
                let env = (t / 0.025).min(1.0) * ((0.25 - t) / 0.07).clamp(0.0, 1.0);
                let sample = ((t * 660.0 * std::f32::consts::TAU).sin() * env * 3500.0) as i16;
                let (l, r) = if right {
                    (0_i16, sample)
                } else {
                    (sample, 0_i16)
                };
                bytes.extend(l.to_le_bytes());
                bytes.extend(r.to_le_bytes());
            }
            let _ = stdin.write_all(&bytes);
        }
        let _ = child.wait();
    });
    Ok(())
}
pub fn play(prefs: &crate::config::Sound) {
    if prefs.alert_sound == "none" || prefs.alert_volume == 0 {
        return;
    }
    let frequency = match prefs.alert_sound.as_str() {
        "glass" => 880.0,
        "pop" => 420.0,
        _ => 660.0,
    };
    let volume = prefs.alert_volume.min(100) * 65536 / 100;
    std::thread::spawn(move || {
        let Ok(mut child) = Command::new("timeout")
            .args([
                "2s",
                "pacat",
                "--playback",
                "--raw",
                "--format=s16le",
                "--rate=22050",
                "--channels=1",
                "--stream-name",
                ALERT_STREAM,
                "--property",
                &format!("{INTERNAL_SOUND_PROPERTY}=1"),
                &format!("--volume={volume}"),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            return;
        };
        if let Some(mut stdin) = child.stdin.take() {
            let mut data = Vec::with_capacity(4000);
            for i in 0..2205 {
                let t = i as f32 / 22050.0;
                let env = (1.0 - t / 0.1).max(0.0).powi(2);
                let sample = ((t * frequency * std::f32::consts::TAU).sin() * env * 5000.0) as i16;
                data.extend(sample.to_le_bytes());
            }
            let _ = stdin.write_all(&data);
        }
        let _ = child.wait();
    });
}
