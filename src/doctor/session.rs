//! Only enumerate registry globals and select an adapter. No mapped surfaces,
//! clipboard offers, launcher connections or desktop settings writes.
use super::{Report, first_line};
use std::env;
use wayland_client::{Connection, globals::registry_queue_init};

pub(super) fn wayland() -> i32 {
    let Ok(connection) = Connection::connect_to_env() else {
        return 1;
    };
    let Ok((globals, _queue)) = registry_queue_init::<crate::app::App>(&connection) else {
        return 1;
    };
    for global in globals.contents().clone_list() {
        println!("{} {}", global.interface, global.version);
    }
    0
}

pub(super) fn gpu() -> i32 {
    let instance = crate::renderer::gpu_instance();
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        compatible_surface: None,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    })) else {
        return 1;
    };
    let info = adapter.get_info();
    println!(
        "{:?} {:?} {} {}",
        info.backend,
        info.device_type,
        first_line(&info.name),
        if info.driver_info.is_empty() {
            first_line(&info.driver)
        } else {
            first_line(&info.driver_info)
        }
    );
    0
}

impl Report {
    pub(super) fn session(&mut self) {
        match crate::ipc::socket_path(env::var_os("XDG_RUNTIME_DIR").map(Into::into)) {
            Ok(path) => {
                self.ok("XDG_RUNTIME_DIR", "Private directory");
                use std::os::unix::fs::FileTypeExt;
                if path
                    .symlink_metadata()
                    .is_ok_and(|m| !m.file_type().is_socket())
                {
                    self.fail(
                        "IPC",
                        "hks-shell.sock exists but is not a socket. Inspect before starting",
                    );
                }
            }
            Err(_) => self.fail(
                "XDG_RUNTIME_DIR",
                "Use your own private runtime directory (0700) in a login session",
            ),
        }
        if env::var_os("WAYLAND_DISPLAY").is_none_or(|v| v.is_empty()) {
            self.fail(
                "Wayland",
                "Run inside the graphical session with WAYLAND_DISPLAY set",
            );
        } else {
            match Self::child("--internal-doctor-wayland", 3) {
                Ok(list) => self.protocols(&list),
                Err(reason) => self.fail(
                    "Wayland",
                    &format!("Registry {reason}. Check WAYLAND_DISPLAY and the compositor"),
                ),
            }
        }
        match Self::child("--internal-doctor-gpu", 6) {
            Ok(info) if info.contains(" Cpu ") => self.warn(
                "GPU",
                &format!("Software rendering detected. {}", first_line(&info)),
            ),
            Ok(info) if !info.trim().is_empty() => self.ok("GPU", &first_line(&info)),
            _ => self.fail(
                "GPU",
                "No usable adapter. Check the Vulkan loader, driver and WGPU_BACKEND",
            ),
        }
    }

    fn protocols(&mut self, list: &str) {
        let version = |name: &str| {
            list.lines()
                .filter_map(|line| {
                    let (interface, version) = line.split_once(' ')?;
                    (interface == name)
                        .then(|| version.parse::<u32>().ok())
                        .flatten()
                })
                .max()
                .unwrap_or(0)
        };
        self.ok("Wayland", "Connected to the compositor");
        for name in ["wl_compositor", "zwlr_layer_shell_v1", "wp_viewporter"] {
            let v = version(name);
            if v == 0 {
                self.fail(
                    name,
                    "Required by the launcher. Use a compositor supporting this protocol",
                );
            } else {
                self.ok(name, &format!("v{v}"));
            }
        }
        #[cfg(full_shell)]
        if version("xdg_wm_base") == 0 {
            self.warn("xdg_wm_base", "Settings windows unavailable");
        }
        for (name, advice) in [
            ("wl_seat", "No input seat"),
            (
                "wp_fractional_scale_manager_v1",
                "Using integer scale fallback",
            ),
            (
                "ext_background_effect_manager_v1",
                "Native background blur unavailable",
            ),
        ] {
            let v = version(name);
            if v == 0 {
                self.warn(name, advice);
            } else {
                self.ok(name, &format!("v{v}"));
            }
        }
        if let Some(name) = [
            "ext_data_control_manager_v1",
            "zwlr_data_control_manager_v1",
        ]
        .into_iter()
        .find(|n| version(n) > 0)
        {
            self.ok("Clipboard history", name);
        } else {
            self.warn(
                "Clipboard history",
                "No data-control protocol. Clipboard history disabled",
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguishes_launch_requirements_from_optional_protocols() {
        let mut r = Report::default();
        r.protocols("wl_compositor 6\nwp_viewporter 1\nzwlr_layer_shell_v1 4\nwl_seat 7\n");
        assert_eq!(r.failures, 0);
        assert!(r.warnings >= 3);
        let mut r = Report::default();
        r.protocols("wp_viewporter 1\nzwlr_layer_shell_v1_bogus 1\nwl_compositor 0\n");
        assert_eq!(r.failures, 2);
    }
}
