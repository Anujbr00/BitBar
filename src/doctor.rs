#[cfg(unix)]
pub fn run() -> Result<(), String> {
    use std::fs;
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    use std::path::{Path, PathBuf};
    use wayland_client::{
        globals::{registry_queue_init, GlobalListContents},
        protocol::wl_registry,
        Connection, Dispatch, QueueHandle,
    };

    struct RegistryProbe;

    impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for RegistryProbe {
        fn event(
            _: &mut Self,
            _: &wl_registry::WlRegistry,
            _: wl_registry::Event,
            _: &GlobalListContents,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    fn runtime_is_private(path: &Path) -> bool {
        path.is_absolute()
            && fs::metadata(path).is_ok_and(|info| {
                info.is_dir()
                    && info.uid() == unsafe { libc::geteuid() }
                    && info.mode() & 0o077 == 0
            })
    }

    fn native_wayland() -> Result<(), &'static str> {
        let connection = Connection::connect_to_env().map_err(|_| "display unavailable")?;
        let (globals, _queue) = registry_queue_init::<RegistryProbe>(&connection)
            .map_err(|_| "could not read the compositor registry")?;
        let ready = globals.contents().with_list(|globals| {
            [
                "wl_compositor",
                "wl_shm",
                "zwlr_layer_shell_v1",
                "wp_viewporter",
                "wp_fractional_scale_manager_v1",
            ]
            .into_iter()
            .all(|name| globals.iter().any(|global| global.interface == name))
        });
        if ready {
            Ok(())
        } else {
            Err("compositor is missing layer-shell, viewporter, or fractional-scale support")
        }
    }

    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let private_runtime = runtime.as_deref().is_some_and(runtime_is_private);
    println!(
        "Runtime directory: {}",
        if private_runtime {
            "ready"
        } else {
            "missing or not private; use a normal Linux user session"
        }
    );
    let daemon = if private_runtime {
        crate::daemon_lifecycle::summary().unwrap_or_else(|error| error)
    } else {
        "not checked (runtime directory unavailable)".into()
    };
    println!("BitBar daemon: {daemon}");
    println!(
        "Native Wayland surfaces: {}",
        match native_wayland() {
            Ok(()) => "ready",
            Err(reason) => reason,
        }
    );
    for (tool, role) in [
        ("fc-match", "font selection"),
        ("fuzzel", "fallback search popup"),
        ("mpv", "fallback audio"),
        ("yt-dlp", "fallback stream resolution"),
        ("playerctl", "optional media controls"),
        ("secret-tool", "optional Secret Service login storage"),
        ("wl-paste", "optional login clipboard import"),
        (
            "python3",
            "optional browser login import; requires the yt-dlp module",
        ),
    ] {
        println!(
            "{tool}: {} ({role})",
            if crate::platform::on_path(tool) {
                "found"
            } else {
                "not found"
            }
        );
    }
    let bus = std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|value| !value.is_empty())
        || runtime.is_some_and(|path| {
            fs::metadata(path.join("bus")).is_ok_and(|info| info.file_type().is_socket())
        });
    println!(
        "MPRIS session bus: {}",
        if bus { "configured" } else { "not detected" }
    );
    if !private_runtime {
        return Err(
            "the daemon needs an absolute, private XDG_RUNTIME_DIR owned by this user".into(),
        );
    }
    Ok(())
}

#[cfg(windows)]
pub fn run() -> Result<(), String> {
    use cpal::traits::{DeviceTrait, HostTrait};

    let runtime = crate::platform::runtime_root_dir();
    println!(
        "Runtime directory: {}",
        match &runtime {
            Ok(path) => format!("ready ({})", path.display()),
            Err(err) => err.clone(),
        }
    );
    println!(
        "BitBar daemon: {}",
        crate::daemon_lifecycle::summary().unwrap_or_else(|e| e)
    );
    let host = cpal::default_host();
    let audio = match host.default_output_device() {
        Some(dev) => format!("ready ({})", dev.name().unwrap_or_else(|_| "WASAPI".into())),
        None => "no default audio output device".into(),
    };
    println!("WASAPI audio output: {audio}");
    println!("Native Windows surfaces: ready (Win32 layered UI)");
    for (tool, role) in [
        ("yt-dlp", "fallback stream resolution"),
        ("mpv", "optional fallback audio"),
        ("deno", "optional YouTube JS runtime"),
        ("python", "optional browser login import"),
    ] {
        println!(
            "{tool}: {} ({role})",
            if crate::platform::on_path(tool) {
                "found"
            } else {
                "not found"
            }
        );
    }
    runtime.map(|_| ())
}
