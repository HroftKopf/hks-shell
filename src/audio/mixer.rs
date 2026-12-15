//! Attribute streams to applications and group them for the mixer.
use super::Device;
#[derive(Clone, Debug)]
pub struct AppGroup {
    pub key: u64,
    pub title: String,
    pub icon: String,
    pub members: Vec<u32>,
}
fn generic_name(n: &str) -> bool {
    let n = n.to_lowercase();
    n.contains("voiceengine")
        || n == "webrtc"
        || n == "audio stream"
        || n.starts_with("audio stream ")
}
fn canonical(s: &str) -> String {
    let s = s.trim().to_ascii_lowercase();
    let s = s
        .rsplit('/')
        .next()
        .unwrap_or(&s)
        .trim_end_matches(".desktop");
    match s {
        "zen" | "zen-bin" | "zen-browser" | "app.zen_browser.zen" => "zen".into(),
        "dota2" | "dota 2" => "dota2".into(),
        "discord" | "discordcanary" | "com.discordapp.discord" => "discord".into(),
        _ => s.to_owned(),
    }
}
fn identity(d: &Device) -> String {
    if !d.app_id.is_empty() {
        format!("app:{}", canonical(&d.app_id))
    } else if !d.app_binary.is_empty() {
        format!("app:{}", canonical(&d.app_binary))
    } else if !generic_name(&d.description) {
        format!("app:{}", canonical(&d.description))
    } else {
        format!("stream:{}", d.name)
    }
}
fn app_title(d: &Device) -> String {
    let raw = if generic_name(&d.description) && !d.app_binary.is_empty() {
        d.app_binary.as_str()
    } else {
        d.description.as_str()
    };
    match canonical(raw).as_str() {
        "zen" => "Zen Browser".into(),
        "dota2" => "Dota 2".into(),
        "discord" => "Discord".into(),
        _ => {
            if generic_name(raw) {
                "Voice / audio stream".into()
            } else {
                raw.to_owned()
            }
        }
    }
}
pub fn group_streams(streams: &[Device]) -> Vec<AppGroup> {
    use std::{
        collections::BTreeMap,
        hash::{Hash, Hasher},
    };
    let mut groups: BTreeMap<String, AppGroup> = BTreeMap::new();
    for d in streams {
        let Ok(id) = d.name.parse::<u32>() else {
            continue;
        };
        // WebRTC often labels streams with an engine name. Attribute only
        // using matching process identity, never guess from the engine label.
        // Resolve incomplete metadata to a unique richer identity. An
        // engine name alone is not sufficient evidence of ownership.
        let owner = if d.app_id.is_empty() || generic_name(&d.description) {
            let mut candidates = streams
                .iter()
                .filter(|other| {
                    !generic_name(&other.description)
                        && (d.app_id.is_empty() || canonical(&d.app_id) == canonical(&other.app_id))
                        && ((!d.app_pid.is_empty() && d.app_pid == other.app_pid)
                            || (!d.app_binary.is_empty()
                                && canonical(&d.app_binary) == canonical(&other.app_binary))
                            || (!generic_name(&d.description)
                                && canonical(&d.description) == canonical(&other.description)))
                })
                .filter(|other| !other.app_id.is_empty() || !other.app_binary.is_empty())
                .collect::<Vec<_>>();
            if !d.app_pid.is_empty() && candidates.iter().any(|o| o.app_pid == d.app_pid) {
                candidates.retain(|o| o.app_pid == d.app_pid);
            }
            if candidates.iter().any(|o| !o.app_id.is_empty()) {
                candidates.retain(|o| !o.app_id.is_empty());
            }
            candidates
                .first()
                .copied()
                .filter(|first| {
                    candidates
                        .iter()
                        .all(|other| identity(other) == identity(first))
                })
                .unwrap_or(d)
        } else {
            d
        };
        let key = identity(owner);
        let entry = groups.entry(key.clone()).or_insert_with(|| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            key.hash(&mut h);
            let icon = if !owner.app_icon.is_empty() {
                owner.app_icon.clone()
            } else if !owner.app_id.is_empty() {
                owner.app_id.clone()
            } else if !owner.app_binary.is_empty() {
                owner.app_binary.clone()
            } else {
                canonical(&owner.description)
            };
            AppGroup {
                key: h.finish(),
                title: app_title(owner),
                icon,
                members: Vec::new(),
            }
        });
        entry.members.push(id);
    }
    let mut groups = groups.into_values().collect::<Vec<_>>();
    groups.sort_by(|a, b| {
        a.title
            .to_lowercase()
            .cmp(&b.title.to_lowercase())
            .then(a.key.cmp(&b.key))
    });
    groups
}
