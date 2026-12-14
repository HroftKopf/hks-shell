//! Asynchronous Niri display discovery and confirmation.
use std::{
    io::{BufRead, BufReader, Write},
    process::{ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};
const HELPER: &str = include_str!("../scripts/display-bridge.py");
#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub name: String,
    pub make: String,
    pub model: String,
    pub mode: String,
    pub scale: f32,
    pub transform: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub vrr_supported: bool,
    pub vrr_enabled: bool,
    pub modes: Vec<String>,
}
impl Output {
    pub fn title(&self) -> String {
        if self.model.is_empty() {
            self.name.clone()
        } else if self.make.is_empty() || self.model.starts_with(&self.make) {
            format!("{} · {}", self.model, self.name)
        } else {
            format!("{} {} · {}", self.make, self.model, self.name)
        }
    }
}
fn decode(s: &str) -> Option<String> {
    if s.len() % 2 != 0 || !s.is_ascii() {
        return None;
    }
    String::from_utf8(
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
            .collect::<Option<Vec<_>>>()?,
    )
    .ok()
}
fn parse(line: &str) -> Option<Output> {
    let f = line
        .strip_prefix("O\t")?
        .split('\t')
        .map(decode)
        .collect::<Option<Vec<_>>>()?;
    if f.len() != 13 {
        return None;
    }
    Some(Output {
        name: f[0].clone(),
        make: f[1].clone(),
        model: f[2].clone(),
        mode: f[3].clone(),
        scale: f[4].parse().ok()?,
        transform: f[5].clone(),
        x: f[6].parse().ok()?,
        y: f[7].parse().ok()?,
        width: f[8].parse().ok()?,
        height: f[9].parse().ok()?,
        vrr_supported: f[10] == "1",
        vrr_enabled: f[11] == "1",
        modes: f[12]
            .split(',')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
    })
}
fn query() -> Result<Vec<Output>, String> {
    let out = Command::new("python3")
        .args(["-c", HELPER, "list"])
        .output()
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        return Err(text
            .strip_prefix("ERROR\t")
            .unwrap_or("Cannot query Niri displays")
            .trim()
            .into());
    }
    Ok(text.lines().filter_map(parse).collect())
}
#[derive(Default)]
pub struct Displays {
    pub outputs: Vec<Output>,
    pub selected: Option<String>,
    pub error: Option<String>,
    pub ready: bool,
    query: Option<Receiver<Result<Vec<Output>, String>>>,
    last: Option<Instant>,
    preview: Option<Receiver<String>>,
    input: Option<ChildStdin>,
    pub deadline: Option<Instant>,
    pub status: Option<String>,
    countdown: Option<u64>,
}
impl Displays {
    pub fn output(&self) -> Option<&Output> {
        self.outputs
            .iter()
            .find(|o| Some(&o.name) == self.selected.as_ref())
            .or_else(|| self.outputs.first())
    }
    pub fn busy(&self) -> bool {
        self.preview.is_some()
    }
    pub fn pending(&self) -> bool {
        self.busy() || self.query.is_some()
    }
    pub fn refresh(&mut self) {
        if self.query.is_some() {
            return;
        }
        self.last = Some(Instant::now());
        let (tx, rx) = mpsc::channel();
        self.query = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(query());
        });
    }
    pub fn select(&mut self, index: usize) {
        if !self.busy() {
            if let Some(o) = self.outputs.get(index) {
                self.selected = Some(o.name.clone());
            }
        }
    }
    pub fn start(&mut self, field: &str, value: &str) {
        if self.busy() {
            return;
        }
        let Some(o) = self.output() else {
            return;
        };
        let name = o.name.clone();
        let child = Command::new("python3")
            .args(["-c", HELPER, "preview", &name, field, value])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn();
        match child {
            Ok(mut child) => {
                self.input = child.stdin.take();
                let stdout = child.stdout.take().unwrap();
                let (tx, rx) = mpsc::channel();
                self.preview = Some(rx);
                self.status = Some("Applying display change…".into());
                self.deadline = None;
                std::thread::spawn(move || {
                    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                        let _ = tx.send(line);
                    }
                    let _ = child.wait();
                });
            }
            Err(e) => self.status = Some(e.to_string()),
        }
    }
    pub fn decide(&mut self, keep: bool) {
        if let Some(mut input) = self.input.take() {
            let _ = writeln!(input, "{}", if keep { "keep" } else { "revert" });
        }
        self.deadline = None;
    }
    pub fn poll(&mut self, active: bool) -> bool {
        let now = Instant::now();
        let mut changed = false;
        if let Some(rx) = self.preview.as_ref() {
            let mut done = false;
            loop {
                match rx.try_recv() {
                    Ok(line) => {
                        changed = true;
                        match line.as_str() {
                            "READY" => {
                                self.deadline = Some(now + Duration::from_secs(15));
                                self.status = Some("Keep these display settings?".into());
                            }
                            "KEPT" => {
                                self.status = Some("Applied for this session".into());
                                done = true;
                            }
                            "REVERTED" => {
                                self.status = Some("Previous settings restored".into());
                                done = true;
                            }
                            _ => {
                                self.status =
                                    Some(line.strip_prefix("ERROR\t").unwrap_or(&line).into());
                                done = true;
                            }
                        }
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        if !done {
                            self.status = Some("Display helper exited".into());
                        }
                        done = true;
                        changed = true;
                        break;
                    }
                }
            }
            if done {
                self.preview = None;
                self.input = None;
                self.deadline = None;
                self.refresh();
            }
        }
        let seconds = self
            .deadline
            .map(|t| t.saturating_duration_since(now).as_secs() + 1);
        if self.countdown != seconds {
            self.countdown = seconds;
            changed = true;
        }
        if let Some(rx) = self.query.as_ref() {
            match rx.try_recv() {
                Ok(result) => {
                    self.query = None;
                    self.ready = true;
                    match result {
                        Ok(outputs) => {
                            changed |= self.outputs != outputs || self.error.is_some();
                            self.outputs = outputs;
                            self.error = None;
                            if self.output().is_some()
                                && !self
                                    .outputs
                                    .iter()
                                    .any(|o| Some(&o.name) == self.selected.as_ref())
                            {
                                self.selected = self.outputs.first().map(|o| o.name.clone());
                            }
                        }
                        Err(e) => {
                            changed = true;
                            self.error = Some(e);
                        }
                    }
                    changed = true;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.query = None;
                    self.ready = true;
                    self.error = Some("Display discovery stopped".into());
                    changed = true;
                }
                _ => {}
            }
        }
        if active
            && self
                .last
                .is_none_or(|t| now.duration_since(t) >= Duration::from_secs(2))
        {
            self.refresh();
        }
        changed
    }
}
#[derive(Clone, Debug)]
pub struct Choice {
    pub label: String,
    pub value: String,
}
pub fn choices(o: &Output, kind: usize) -> Vec<Choice> {
    let make = |label: String, value: String| Choice { label, value };
    match kind {
        0 => {
            let mut sizes = Vec::new();
            for mode in &o.modes {
                if let Some((size, _)) = mode.split_once('@') {
                    if !sizes.iter().any(|(s, _)| s == size) {
                        sizes.push((size.to_owned(), mode.clone()));
                    }
                }
            }
            sizes
                .into_iter()
                .map(|(size, mode)| make(size.replace('x', " × "), mode))
                .collect()
        }
        1 => {
            let size = o.mode.split('@').next().unwrap_or("");
            o.modes
                .iter()
                .filter_map(|m| {
                    let (s, hz) = m.split_once('@')?;
                    if s != size {
                        return None;
                    }
                    Some(make(
                        format!("{} Hz", hz.trim_end_matches('0').trim_end_matches('.')),
                        m.clone(),
                    ))
                })
                .collect()
        }
        2 => {
            let mut list: Vec<_> = (80..=300)
                .step_by(20)
                .map(|p| make(format!("{p}%"), (p as f32 / 100.0).to_string()))
                .collect();
            list.push(make("Custom…".into(), "custom".into()));
            list
        }
        _ => [
            "normal",
            "90",
            "180",
            "270",
            "flipped",
            "flipped-90",
            "flipped-180",
            "flipped-270",
        ]
        .into_iter()
        .map(|v| {
            make(
                if v == "normal" {
                    "Standard".into()
                } else if v.starts_with("flipped") {
                    v.replace('-', " ")
                } else {
                    format!("{v}°")
                },
                v.into(),
            )
        })
        .collect(),
    }
}
/// Accept a percentage, not a scale factor. Reject non-finite/out-of-range
/// values before launching the independent preview watchdog.
pub fn custom_scale(text: &str) -> Option<f32> {
    let text = text.trim();
    let text = text
        .strip_suffix('%')
        .unwrap_or(text)
        .trim()
        .replace(',', ".");
    if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return None;
    }
    let p = text.parse::<f32>().ok()?;
    (p.is_finite() && (75.0..=300.0).contains(&p)).then_some(p / 100.0)
}
pub fn scale_text(scale: f32) -> String {
    format!("{:.2}", scale * 100.0)
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}
pub fn selected(o: &Output, kind: usize, c: &Choice) -> bool {
    match kind {
        0 => o.mode.split('@').next() == c.value.split('@').next(),
        1 => o.mode == c.value,
        2 => {
            if c.value == "custom" {
                !(80..=300)
                    .step_by(20)
                    .any(|p| (o.scale - p as f32 / 100.0).abs() < 0.001)
            } else {
                c.value
                    .parse::<f32>()
                    .is_ok_and(|v| (o.scale - v).abs() < 0.001)
            }
        }
        _ => o.transform == c.value,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn custom_percent_validation_and_label() {
        for (text, expected) in [
            ("80", 0.8),
            ("110%", 1.1),
            ("125.5", 1.255),
            ("125,5", 1.255),
            ("75", 0.75),
            ("300", 3.0),
        ] {
            assert!((custom_scale(text).unwrap() - expected).abs() < 0.0001);
        }
        for text in [
            "", "NaN", "inf", "74", "301", "1.2", "12..5", "-100", "120%%",
        ] {
            assert!(custom_scale(text).is_none());
        }
        assert_eq!(scale_text(1.2), "120");
        assert_eq!(scale_text(1.255), "125.5");
    }
    #[test]
    fn parse_and_filter_modes() {
        let fields = [
            "DP-1",
            "Vendor",
            "Monitor",
            "3440x1440@180.000",
            "1.2",
            "normal",
            "0",
            "0",
            "2867",
            "1200",
            "1",
            "0",
            "3440x1440@180.000,3440x1440@60.000,1920x1080@60.000",
        ];
        let line = format!(
            "O\t{}",
            fields
                .iter()
                .map(|s| s
                    .bytes()
                    .map(|b| format!("{b:02x}"))
                    .collect::<Vec<_>>()
                    .join(""))
                .collect::<Vec<_>>()
                .join("\t")
        );
        let mut o = parse(&line).unwrap();
        assert_eq!(choices(&o, 0).len(), 2);
        assert_eq!(choices(&o, 1).len(), 2);
        let scales = choices(&o, 2);
        assert_eq!(scales.len(), 13);
        assert_eq!(scales[0].label, "80%");
        assert_eq!(scales[11].label, "300%");
        assert_eq!(scales[12].value, "custom");
        assert!(selected(&o, 2, &scales[2]));
        assert!(!selected(&o, 2, &scales[12]));
        o.scale = 1.1;
        assert!(selected(&o, 2, &scales[12]));
    }
}
