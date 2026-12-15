//! Manage the single global swaybg command in a user's Niri configuration.
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};
use std::os::fd::OwnedFd;
use std::os::unix::{
    ffi::OsStrExt,
    fs::{MetadataExt, OpenOptionsExt},
};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::Duration,
};
#[derive(Debug)]
struct Entry {
    line: usize,
    path: PathBuf,
    mode: String,
}
fn config_path() -> Result<PathBuf, String> {
    std::env::var_os("NIRI_CONFIG")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("XDG_CONFIG_HOME")
                .filter(|p| !p.is_empty())
                .map(PathBuf::from)
                .map(|p| p.join("niri/config.kdl"))
        })
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|p| p.join(".config/niri/config.kdl"))
        })
        .ok_or("Niri configuration path unavailable")?
        .canonicalize()
        .map_err(|e| format!("Niri configuration: {e}"))
}
fn valid_path(path: &Path) -> bool {
    path.is_absolute()
        && path
            .to_str()
            .is_some_and(|s| !s.chars().any(|c| c == '"' || c == '\\' || c.is_control()))
}
fn image_path(path: &Path) -> bool {
    path.extension().and_then(|s| s.to_str()).is_some_and(|s| {
        matches!(
            s.to_ascii_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "bmp" | "webp"
        )
    })
}
// Deliberately support only the simple single-line command, not arbitrary KDL.
fn entry(text: &str) -> Result<Entry, String> {
    let mut found = None;
    let mut comments = 0usize;
    for (line, raw) in text.lines().enumerate() {
        let t = raw.trim();
        if comments == 0 && (t.starts_with("//") || t.starts_with("/-")) {
            continue;
        }
        comments += t.matches("/*").count();
        if comments == 0 && t.starts_with("spawn-at-startup") && t.contains("swaybg") {
            let parts = t["spawn-at-startup".len()..]
                .trim()
                .split('"')
                .collect::<Vec<_>>();
            if found.is_some()
                || parts.len() != 11
                || [0, 2, 4, 6, 8].iter().any(|&i| !parts[i].trim().is_empty())
                || !matches!(parts[10].trim(), "" | ";")
                || parts[1] != "swaybg"
                || parts[3] != "-i"
                || parts[7] != "-m"
                || !valid_path(Path::new(parts[5]))
                || !matches!(parts[9], "fill" | "fit" | "stretch" | "center" | "tile")
            {
                return Err("Unsupported swaybg startup syntax; configuration unchanged.".into());
            }
            found = Some(Entry {
                line,
                path: PathBuf::from(parts[5]),
                mode: parts[9].into(),
            });
        }
        comments = comments.saturating_sub(t.matches("*/").count());
    }
    found.ok_or("No supported swaybg startup entry in Niri config.".into())
}
fn replace(text: &str, e: &Entry, path: &Path) -> Result<String, String> {
    if !valid_path(path) {
        return Err("Unsupported wallpaper filename.".into());
    }
    let mut output = String::new();
    for (i, line) in text.split_inclusive('\n').enumerate() {
        if i != e.line {
            output.push_str(line);
            continue;
        }
        let needle = format!("\"{}\"", e.path.display());
        if line.matches(&needle).count() != 1 {
            return Err("Ambiguous wallpaper path.".into());
        }
        output.push_str(&line.replacen(&needle, &format!("\"{}\"", path.display()), 1));
    }
    Ok(output)
}
const HISTORY_LIMIT: usize = 24;
fn history_path() -> Result<PathBuf, String> {
    crate::config::path()
        .and_then(|p| p.parent().map(|d| d.join("wallpaper-history.txt")))
        .ok_or("History path unavailable".into())
}
fn recent(current: &Path) -> Vec<PathBuf> {
    let mut files = vec![current.to_path_buf()];
    if let Ok(path) = history_path()
        && let Ok(text) = fs::read_to_string(path)
    {
        for line in text.lines() {
            let p = PathBuf::from(line);
            if valid_path(&p) && p.is_file() && !files.contains(&p) {
                files.push(p);
            }
            if files.len() >= HISTORY_LIMIT {
                break;
            }
        }
    }
    files
}
fn save_history(current: &Path, previous: Option<&Path>) -> Result<(), String> {
    let mut files = recent(current);
    if let Some(p) = previous.filter(|p| *p != current && p.is_file()) {
        files.retain(|f| f != p);
        files.insert(1, p.to_path_buf());
    }
    files.truncate(HISTORY_LIMIT);
    let path = history_path()?;
    let dir = path.parent().ok_or("Missing history directory")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!(".wallpaper-history-{}.tmp", std::process::id()));
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|e| e.to_string())?;
    let result = (|| -> std::io::Result<()> {
        for p in files {
            writeln!(f, "{}", p.display())?;
        }
        f.sync_all()?;
        fs::rename(&tmp, &path)
    })();
    let _ = fs::remove_file(&tmp);
    result.map_err(|e| e.to_string())
}
// Keep source proportions in the cache; crop only for the actual display frame.
fn preview_image(img: &image::DynamicImage) -> image::DynamicImage {
    img.thumbnail(640, 640)
}
fn thumb(path: &Path) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};
    let meta = fs::metadata(path).ok()?;
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hash);
    meta.len().hash(&mut hash);
    meta.modified().ok()?.hash(&mut hash);
    let cache = std::env::var_os("XDG_CACHE_HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|p| p.join(".cache"))
        })?
        .join("hks-shell/wallpapers");
    fs::create_dir_all(&cache).ok()?;
    let dest = cache.join(format!("{:016x}-v3.png", hash.finish()));
    if dest.is_file() {
        return Some(dest);
    }
    let mut reader = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let img = preview_image(&reader.decode().ok()?);
    let temp = cache.join(format!(
        ".{:016x}-{}.png",
        hash.finish(),
        std::process::id()
    ));
    if img
        .save_with_format(&temp, image::ImageFormat::Png)
        .is_err()
    {
        let _ = fs::remove_file(&temp);
        return None;
    }
    if fs::rename(&temp, &dest).is_err() {
        let _ = fs::remove_file(&temp);
        return None;
    }
    Some(dest)
}
#[derive(Default)]
struct View {
    current: Option<PathBuf>,
    mode: String,
    files: Vec<PathBuf>,
    previews: std::collections::HashMap<PathBuf, PathBuf>,
}
fn load() -> Result<View, String> {
    let text = fs::read_to_string(config_path()?).map_err(|e| e.to_string())?;
    let e = entry(&text)?;
    let files = recent(&e.path);
    let previews = files
        .iter()
        .filter_map(|p| thumb(p).map(|t| (p.clone(), t)))
        .collect();
    Ok(View {
        current: Some(e.path),
        mode: e.mode,
        files,
        previews,
    })
}
fn pick_photo() -> Result<Option<PathBuf>, String> {
    let mut command = Command::new("zenity");
    command.args([
        "--file-selection",
        "--title=Add Photo",
        "--file-filter=Images | *.png *.jpg *.jpeg *.webp *.bmp *.PNG *.JPG *.JPEG *.WEBP *.BMP",
    ]);
    let result = match command.output() {
        Ok(o) => o,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Command::new("kdialog")
            .args([
                "--getopenfilename",
                ".",
                "*.png *.jpg *.jpeg *.webp *.bmp|Images",
                "--title",
                "Add Photo",
            ])
            .output()
            .map_err(|_| "Install zenity or kdialog to select photos.".to_owned())?,
        Err(e) => return Err(e.to_string()),
    };
    if result.status.code() == Some(1) {
        return Ok(None);
    }
    if !result.status.success() {
        return Err("Photo chooser could not open.".into());
    }
    let path = String::from_utf8(result.stdout).map_err(|_| "Invalid filename encoding")?;
    let path = PathBuf::from(path.trim_end_matches(['\r', '\n']));
    if !valid_path(&path) || !path.is_file() || !image_path(&path) {
        return Err("Choose a supported local image.".into());
    }
    Ok(Some(path))
}
// Bind the signal to the process before reading its identity. If it exits,
// the descriptor cannot start referring to a different process with this PID.
struct PreviousWallpaper {
    proc_dir: PathBuf,
    handle: OwnedFd,
}

fn matches_wallpaper(dir: &Path, e: &Entry) -> bool {
    let (Some(display), Some(runtime)) = (
        std::env::var_os("WAYLAND_DISPLAY"),
        std::env::var_os("XDG_RUNTIME_DIR"),
    ) else {
        return false;
    };
    if !fs::metadata(dir).is_ok_and(|m| m.uid() == rustix::process::getuid().as_raw())
        || !fs::read_link(dir.join("exe"))
            .is_ok_and(|exe| exe.file_name().is_some_and(|s| s == "swaybg"))
    {
        return false;
    }
    let Ok(cmd) = fs::read(dir.join("cmdline")) else {
        return false;
    };
    let mut args = cmd.strip_suffix(&[0]).unwrap_or(&cmd).split(|&v| v == 0);
    if args.next().and_then(|a| a.rsplit(|&v| v == b'/').next()) != Some(b"swaybg".as_slice())
        || !args.eq([
            b"-i".as_slice(),
            e.path.as_os_str().as_bytes(),
            b"-m",
            e.mode.as_bytes(),
        ])
    {
        return false;
    }
    let Ok(env) = fs::read(dir.join("environ")) else {
        return false;
    };
    let has = |key: &[u8], value: &[u8]| {
        env.split(|&v| v == 0)
            .any(|line| line.strip_prefix(key) == Some(value))
    };
    has(b"WAYLAND_DISPLAY=", display.as_bytes()) && has(b"XDG_RUNTIME_DIR=", runtime.as_bytes())
}

fn matching_processes(e: &Entry) -> Vec<PreviousWallpaper> {
    let Ok(procs) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    procs
        .flatten()
        .filter_map(|p| {
            let pid = Pid::from_raw(p.file_name().to_str()?.parse().ok()?)?;
            let proc_dir = p.path();
            if fs::read(proc_dir.join("comm")).ok()? != b"swaybg\n" {
                return None;
            }
            let handle = pidfd_open(pid, PidfdFlags::empty()).ok()?;
            matches_wallpaper(&proc_dir, e).then_some(PreviousWallpaper { proc_dir, handle })
        })
        .collect()
}

fn apply(path: &Path, force_fill: bool) -> Result<String, String> {
    let path = path.canonicalize().map_err(|e| e.to_string())?;
    if !path.is_file() || !image_path(&path) || !valid_path(&path) {
        return Err("Choose a supported local image.".into());
    }
    let _edit = crate::system_glass::NIRI_EDIT
        .lock()
        .map_err(|_| "Niri editor stopped")?;
    let cfg = config_path()?;
    let original = fs::read_to_string(&cfg).map_err(|e| e.to_string())?;
    let e = entry(&original)?;
    let mode = if force_fill { "fill" } else { e.mode.as_str() };
    if e.path == path && mode == e.mode {
        return Ok("Already selected.".into());
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return Err("No Wayland session.".into());
    }
    let mut updated = replace(&original, &e, &path)?;
    if mode != e.mode {
        let mut lines = updated
            .split_inclusive('\n')
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let line = &mut lines[e.line];
        let needle = format!("\"{}\"", e.mode);
        let offset = line.rfind(&needle).ok_or("Missing wallpaper mode")?;
        line.replace_range(offset..offset + needle.len(), "\"fill\"");
        updated = lines.concat();
    }
    let dir = cfg.parent().ok_or("Missing configuration directory")?;
    let tmp = dir.join(format!(".hks-wallpaper-{}.kdl", std::process::id()));
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|e| e.to_string())?;
    let result = (|| -> Result<String, String> {
        f.set_permissions(fs::metadata(&cfg).map_err(|e| e.to_string())?.permissions())
            .map_err(|e| e.to_string())?;
        f.write_all(updated.as_bytes()).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
        crate::system_glass::validate_wallpaper(&tmp)?;
        if fs::read_to_string(&cfg).map_err(|e| e.to_string())? != original {
            return Err("Niri configuration changed externally; retry.".into());
        }
        let old = matching_processes(&e);
        let mut child = Command::new("swaybg")
            .arg("-i")
            .arg(&path)
            .arg("-m")
            .arg(mode)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        std::thread::sleep(Duration::from_millis(250));
        match child.try_wait() {
            Ok(None) => {}
            Ok(Some(_)) => return Err("swaybg failed to start; original unchanged.".into()),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.to_string());
            }
        }
        let save = (|| -> Result<(), String> {
            if fs::read_to_string(&cfg).map_err(|e| e.to_string())? != original {
                return Err("Niri configuration changed externally; retry.".into());
            }
            fs::rename(&tmp, &cfg).map_err(|e| e.to_string())
        })();
        if let Err(err) = save {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }
        crate::reap::reap(child);
        let mut failed = false;
        for previous in &old {
            // Recheck for an exec or a session change during startup. Never
            // fall back to a numeric signal if pidfds are unavailable.
            if !matches_wallpaper(&previous.proc_dir, &e)
                || pidfd_send_signal(&previous.handle, Signal::TERM).is_err()
            {
                failed = true;
            }
        }
        Ok(if failed || old.is_empty() {
            "Saved. Previous swaybg process not confirmed stopped.".into()
        } else {
            "Wallpaper applied and saved to Niri.".into()
        })
    })();
    let _ = fs::remove_file(&tmp);
    result
}
// An editor works in normalized source coordinates. Zoom shrinks the crop;
// panning never permits empty areas outside the source image.
#[derive(Clone, Debug)]
pub struct CropEditor {
    pub source: PathBuf,
    pub preview: PathBuf,
    pub dimensions: [u32; 2],
    pub aspect: f32,
    pub center: [f32; 2],
    pub zoom: f32,
}
impl CropEditor {
    fn new(source: PathBuf, aspect: f32) -> Result<Self, String> {
        let source = source.canonicalize().map_err(|e| e.to_string())?;
        let preview = thumb(&source).ok_or("Cannot decode this image.")?;
        let (w, h) = image::image_dimensions(&source).map_err(|e| e.to_string())?;
        if w == 0 || h == 0 {
            return Err("Invalid image dimensions.".into());
        }
        Ok(Self {
            source,
            preview,
            dimensions: [w, h],
            aspect: aspect.clamp(0.1, 10.0),
            center: [0.5; 2],
            zoom: 1.0,
        })
    }
    pub fn crop(&self) -> [f32; 4] {
        let [w, h] = self.dimensions;
        let ratio = w as f32 / h as f32;
        let cw = (self.aspect / ratio).min(1.0) / self.zoom;
        let ch = (ratio / self.aspect).min(1.0) / self.zoom;
        let x = self.center[0].clamp(cw * 0.5, 1.0 - cw * 0.5) - cw * 0.5;
        let y = self.center[1].clamp(ch * 0.5, 1.0 - ch * 0.5) - ch * 0.5;
        [x, y, cw, ch]
    }
    fn clamp_center(&mut self) {
        let [x, y, w, h] = self.crop();
        self.center = [x + w * 0.5, y + h * 0.5];
    }
    pub fn set_zoom(&mut self, zoom: f32) {
        self.zoom = zoom.clamp(1.0, 4.0);
        self.clamp_center();
    }
    pub fn move_by(&mut self, dx: f32, dy: f32) {
        self.center[0] += dx;
        self.center[1] += dy;
        self.clamp_center();
    }
    pub fn reset(&mut self) {
        self.center = [0.5; 2];
        self.zoom = 1.0;
    }
}
fn crop_pixels(crop: [f32; 4], width: u32, height: u32) -> [u32; 4] {
    let [x, y, w, h] = crop;
    let cw = ((w * width as f32).round() as u32).clamp(1, width);
    let ch = ((h * height as f32).round() as u32).clamp(1, height);
    let left = ((x * width as f32).round() as u32).min(width - cw);
    let top = ((y * height as f32).round() as u32).min(height - ch);
    [left, top, cw, ch]
}
fn save_crop(editor: &CropEditor) -> Result<PathBuf, String> {
    use std::hash::{Hash, Hasher};
    let mut reader = image::ImageReader::open(&editor.source)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().map_err(|e| e.to_string())?;
    if [img.width(), img.height()] != editor.dimensions {
        return Err("Image changed while editing; choose it again.".into());
    }
    let region = crop_pixels(editor.crop(), img.width(), img.height());
    let [x, y, w, h] = region;
    let base = std::env::var_os("XDG_DATA_HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|p| p.join(".local/share"))
        })
        .ok_or("Data directory unavailable")?;
    let meta = fs::metadata(&editor.source).map_err(|e| e.to_string())?;
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    editor.source.hash(&mut hash);
    meta.len().hash(&mut hash);
    meta.modified().ok().hash(&mut hash);
    region.hash(&mut hash);
    let dir = base
        .join("hks-shell/wallpapers")
        .join(format!("{:016x}", hash.finish()));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stem = editor
        .source
        .file_stem()
        .and_then(|v| v.to_str())
        .unwrap_or("Wallpaper");
    let path = dir.join(format!("{stem}.png"));
    if !valid_path(&path) {
        return Err("Unsupported output path.".into());
    }
    if !path.is_file() {
        let temp = dir.join(format!(".crop-{}.png", std::process::id()));
        if let Err(e) = img
            .crop_imm(x, y, w, h)
            .save_with_format(&temp, image::ImageFormat::Png)
        {
            let _ = fs::remove_file(&temp);
            return Err(e.to_string());
        }
        if let Err(e) = fs::rename(&temp, &path) {
            let _ = fs::remove_file(&temp);
            return Err(e.to_string());
        }
    }
    Ok(path)
}
type TaskResult = (Result<View, String>, Option<String>);

#[derive(Default)]
pub struct Wallpaper {
    pub current: Option<PathBuf>,
    pub mode: String,
    pub files: Vec<PathBuf>,
    pub status: Option<String>,
    previews: std::collections::HashMap<PathBuf, PathBuf>,
    task: Option<Receiver<TaskResult>>,
    picker: Option<Receiver<Result<Option<CropEditor>, String>>>,
    pub editor: Option<CropEditor>,
}
impl Wallpaper {
    fn start(&mut self, job: impl FnOnce() -> TaskResult + Send + 'static) {
        if self.busy() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.task = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(job());
        });
    }
    pub fn refresh(&mut self) {
        if self.busy() {
            return;
        }
        self.status = Some("Loading wallpapers…".into());
        self.start(|| (load(), None));
    }
    pub fn busy(&self) -> bool {
        self.task.is_some() || self.picker.is_some()
    }
    pub fn preview(&self, p: &Path) -> Option<&Path> {
        self.previews.get(p).map(PathBuf::as_path)
    }
    fn apply_job(path: PathBuf, previous: Option<PathBuf>, force_fill: bool) -> TaskResult {
        let result = path
            .canonicalize()
            .map_err(|e| e.to_string())
            .and_then(|p| {
                // A thumbnail decode also validates the image before changing Niri.
                if thumb(&p).is_none() {
                    return Err("Cannot decode this image.".into());
                }
                let status = apply(&p, force_fill)?;
                match save_history(&p, previous.as_deref()) {
                    Ok(()) => Ok(status),
                    Err(e) => Ok(format!("{status} History not saved: {e}")),
                }
            });
        (
            load(),
            Some(match result {
                Ok(s) | Err(s) => s,
            }),
        )
    }
    pub fn add_photo(&mut self, aspect: f32) {
        if self.busy() || self.editor.is_some() {
            return;
        }
        self.status = Some("Choose a photo…".into());
        let (tx, rx) = mpsc::channel();
        self.picker = Some(rx);
        std::thread::spawn(move || {
            let result =
                pick_photo().and_then(|p| p.map(|p| CropEditor::new(p, aspect)).transpose());
            let _ = tx.send(result);
        });
    }
    pub fn cancel_editor(&mut self) {
        self.editor = None;
        self.status = None;
    }
    pub fn confirm_editor(&mut self) {
        if self.busy() {
            return;
        }
        let Some(editor) = self.editor.take() else {
            return;
        };
        let previous = self.current.clone();
        self.status = Some("Applying wallpaper…".into());
        self.start(move || match save_crop(&editor) {
            Ok(path) => Self::apply_job(path, previous, true),
            Err(e) => (load(), Some(e)),
        });
    }
    pub fn select(&mut self, index: usize) {
        if self.busy() {
            return;
        }
        let Some(path) = self.files.get(index).cloned() else {
            return;
        };
        let previous = self.current.clone();
        self.status = Some("Applying wallpaper…".into());
        self.start(move || Self::apply_job(path, previous, false));
    }
    pub fn poll(&mut self) -> bool {
        if let Some(rx) = self.picker.as_ref() {
            let result = match rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => return false,
                Err(mpsc::TryRecvError::Disconnected) => Err("Photo chooser stopped.".into()),
            };
            self.picker = None;
            match result {
                Ok(editor) => {
                    self.editor = editor;
                    self.status = None;
                }
                Err(e) => self.status = Some(e),
            }
            return true;
        }
        let Some(rx) = self.task.as_ref() else {
            return false;
        };
        let (result, status) = match rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => {
                (Err("Wallpaper worker stopped.".into()), None)
            }
        };
        self.task = None;
        match result {
            Ok(v) => {
                self.current = v.current;
                self.mode = v.mode;
                self.files = v.files;
                self.previews = v.previews;
                self.status = status;
            }
            Err(e) => {
                self.current = None;
                self.mode.clear();
                self.files.clear();
                self.previews.clear();
                self.status = Some(status.unwrap_or(e));
            }
        }
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn previews_keep_source_aspect_for_dynamic_display_crop() {
        for (w, h) in [(400, 400), (800, 300), (200, 400), (640, 360)] {
            let image = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
                w,
                h,
                image::Rgba([17, 29, 41, 255]),
            ));
            let preview = preview_image(&image).to_rgba8();
            assert!(preview.width() <= 640 && preview.height() <= 640);
            assert!(
                (preview.width() as f32 / preview.height() as f32 - w as f32 / h as f32).abs()
                    < 0.02
            );
            assert!(preview.pixels().all(|p| p.0 == [17, 29, 41, 255]));
        }
    }
    #[test]
    fn crop_keeps_monitor_ratio_and_stays_inside_source() {
        let mut e = CropEditor {
            source: PathBuf::new(),
            preview: PathBuf::new(),
            dimensions: [3000, 4000],
            aspect: 3440.0 / 1440.0,
            center: [0.5; 2],
            zoom: 1.0,
        };
        for zoom in [1.0, 2.0, 4.0] {
            e.set_zoom(zoom);
            e.move_by(5.0, -5.0);
            let [x, y, w, h] = crop_pixels(e.crop(), 3000, 4000);
            assert!(x + w <= 3000 && y + h <= 4000);
            assert!((w as f32 / h as f32 - e.aspect).abs() < 0.03);
        }
    }
    #[test]
    fn process_handle_cannot_signal_after_the_child_has_exited() {
        let mut child = Command::new("sleep").arg("3").spawn().unwrap();
        let handle = pidfd_open(Pid::from_child(&child), PidfdFlags::empty()).unwrap();
        pidfd_send_signal(&handle, Signal::TERM).unwrap();
        assert!(!child.wait().unwrap().success());
        assert_eq!(
            pidfd_send_signal(&handle, Signal::TERM),
            Err(rustix::io::Errno::SRCH)
        );
    }
    #[test]
    fn changes_only_the_wallpaper_path() {
        let src = "// wallpaper\nspawn-at-startup \"swaybg\" \"-i\" \"/home/a/old image.png\" \"-m\" \"fill\"\nspawn-at-startup \"other\"\n";
        let e = entry(src).unwrap();
        assert_eq!(e.mode, "fill");
        assert_eq!(
            replace(src, &e, Path::new("/home/a/new.png")).unwrap(),
            src.replace("old image.png", "new.png")
        );
        assert!(replace(src, &e, Path::new("/home/a/bad\".png")).is_err());
        assert!(entry(&format!("{src}{src}")).is_err());
        assert!(entry("// spawn-at-startup \"swaybg\" \"-i\" \"/a.png\" \"-m\" \"fill\"").is_err());
    }
}
