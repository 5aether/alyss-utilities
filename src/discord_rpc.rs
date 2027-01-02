use std::fs;
use std::os::unix::fs::FileTypeExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::sysutil::which;

/// Discord clients supported out of the box. All are Flatpak apps.
pub(crate) const BUILTIN_CLIENTS: [(&str, &str); 4] = [
    ("org.equicord.equibop", "Equibop"),
    ("dev.vencord.Vesktop", "Vesktop"),
    ("com.discordapp.Discord", "Discord"),
    ("io.github.spacingbat3.webcord", "WebCord"),
];

/// Discord IPC sockets are named `discord-ipc-0` ... `discord-ipc-9`.
pub(crate) const IPC_SLOTS: usize = 10;

/// Words that identify a Discord client among installed Flatpak apps.
const CLIENT_KEYWORDS: [&str; 6] = [
    "discord",
    "vesktop",
    "equibop",
    "webcord",
    "vencord",
    "equicord",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FlatpakLayout {
    /// Flatpak 1.18 and newer: every app has a private runtime dir in
    /// `/run/user/UID/.flatpak/<app-id>/xdg-run`.
    Private,
    /// Older Flatpak: the app runtime dir is `/run/user/UID/app/<app-id>`.
    Legacy,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RpcClient {
    pub(crate) app_id: String,
    pub(crate) name: String,
    pub(crate) installed: bool,
    pub(crate) live: bool,
    pub(crate) builtin: bool,
    pub(crate) socket: Option<PathBuf>,
}

/// The per-user runtime directory, normally `/run/user/<uid>`.
pub(crate) fn runtime_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() }))
}

/// Flatpak 1.18+ creates `/run/user/UID/.flatpak`; older versions do not.
pub(crate) fn flatpak_layout(runtime: &Path) -> FlatpakLayout {
    if runtime.join(".flatpak").is_dir() {
        FlatpakLayout::Private
    } else {
        FlatpakLayout::Legacy
    }
}

/// Directory on the host that holds the Discord IPC sockets of an app.
pub(crate) fn client_socket_dir(
    runtime: &Path,
    app_id: &str,
    layout: FlatpakLayout,
) -> PathBuf {
    match layout {
        FlatpakLayout::Private => runtime.join(".flatpak").join(app_id).join("xdg-run"),
        FlatpakLayout::Legacy => runtime.join("app").join(app_id),
    }
}

/// Accept a Flatpak application ID such as `org.equicord.equibop`.
pub(crate) fn normalize_app_id(raw: &str) -> Result<String, String> {
    let id = raw.trim();
    if id.is_empty() {
        return Err("Type a Flatpak application ID, for example org.example.Client.".into());
    }
    if id.len() > 255 {
        return Err("The application ID is too long.".into());
    }
    if !id.contains('.') {
        return Err(
            "Use the full Flatpak application ID, for example org.example.Client.".into(),
        );
    }
    if id.starts_with('.') || id.ends_with('.') || id.contains("..") {
        return Err("The application ID cannot start or end with a dot, or contain two dots.".into());
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err(
            "Use only letters, digits, dots, hyphens and underscores in the application ID."
                .into(),
        );
    }
    Ok(id.to_string())
}

fn is_builtin(app_id: &str) -> bool {
    BUILTIN_CLIENTS.iter().any(|(id, _)| *id == app_id)
}

fn builtin_name(app_id: &str) -> Option<&'static str> {
    BUILTIN_CLIENTS
        .iter()
        .find(|(id, _)| *id == app_id)
        .map(|(_, name)| *name)
}

fn looks_like_client(app_id: &str) -> bool {
    let lower = app_id.to_ascii_lowercase();
    CLIENT_KEYWORDS.iter().any(|word| lower.contains(word))
}

/// Build the client list from the installed apps and the live sockets found.
/// Pure function so the search logic is easy to test.
pub(crate) fn build_clients(
    installed: &[String],
    live: &[(String, PathBuf)],
    custom: Option<&str>,
) -> Vec<RpcClient> {
    let is_installed = |id: &str| installed.iter().any(|app| app == id);
    let live_socket = |id: &str| {
        live.iter()
            .find(|(app, _)| app == id)
            .map(|(_, path)| path.clone())
    };

    let mut ids: Vec<String> = Vec::new();
    // The four supported clients always come first, in a stable order.
    for (id, _) in BUILTIN_CLIENTS {
        ids.push(id.to_string());
    }
    // Installed apps that look like other Discord clients.
    for app in installed {
        if !ids.iter().any(|id| id == app) && looks_like_client(app) {
            ids.push(app.clone());
        }
    }
    // Apps with a live Discord IPC socket, even when they are not installed
    // in a standard Flatpak store (for example a portable install).
    for (app, _) in live {
        if !ids.iter().any(|id| id == app) && normalize_app_id(app).is_ok() {
            ids.push(app.clone());
        }
    }
    if let Some(custom) = custom {
        if !ids.iter().any(|id| id == custom) {
            ids.push(custom.to_string());
        }
    }

    ids.into_iter()
        .map(|app_id| {
            let socket = live_socket(&app_id);
            let builtin = is_builtin(&app_id);
            RpcClient {
                name: builtin_name(&app_id)
                    .map(str::to_string)
                    .unwrap_or_else(|| app_id.clone()),
                installed: is_installed(&app_id),
                live: socket.is_some(),
                socket,
                builtin,
                app_id,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Detection on the real system
// ---------------------------------------------------------------------------

fn installed_apps() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut stores: Vec<PathBuf> = vec![PathBuf::from("/var/lib/flatpak/app")];
    if let Some(dir) = std::env::var_os("FLATPAK_SYSTEM_DIR") {
        if !dir.is_empty() {
            stores.push(PathBuf::from(dir).join("app"));
        }
    }
    let user_store = std::env::var_os("FLATPAK_USER_DIR")
        .filter(|dir| !dir.is_empty())
        .map(|dir| PathBuf::from(dir).join("app"))
        .or_else(|| {
            std::env::var_os("HOME")
                .map(|home| PathBuf::from(home).join(".local/share/flatpak/app"))
        });
    if let Some(user_store) = user_store {
        stores.push(user_store);
    }
    for store in stores {
        let Ok(entries) = fs::read_dir(&store) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if entry.path().is_dir() && normalize_app_id(&name).is_ok() && !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

fn find_live_socket(dir: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let is_ipc = name
            .strip_prefix("discord-ipc-")
            .is_some_and(|slot| !slot.is_empty() && slot.chars().all(|c| c.is_ascii_digit()));
        if !is_ipc {
            continue;
        }
        let path = entry.path();
        if let Ok(meta) = fs::symlink_metadata(&path) {
            if meta.file_type().is_socket() {
                return Some(path);
            }
        }
    }
    None
}

fn live_sockets(runtime: &Path) -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = Vec::new();
    let mut add = |app_id: String, dir: &Path| {
        if let Some(socket) = find_live_socket(dir) {
            if !out.iter().any(|(id, _)| id == &app_id) {
                out.push((app_id, socket));
            }
        }
    };

    // New Flatpak layout: /run/user/UID/.flatpak/<app-id>/xdg-run/discord-ipc-N.
    if let Ok(entries) = fs::read_dir(runtime.join(".flatpak")) {
        for entry in entries.flatten() {
            let app_id = entry.file_name().to_string_lossy().to_string();
            if normalize_app_id(&app_id).is_err() || !entry.path().is_dir() {
                continue;
            }
            add(app_id, &entry.path().join("xdg-run"));
        }
    }
    // Old Flatpak layout: /run/user/UID/app/<app-id>/discord-ipc-N.
    if let Ok(entries) = fs::read_dir(runtime.join("app")) {
        for entry in entries.flatten() {
            let app_id = entry.file_name().to_string_lossy().to_string();
            if normalize_app_id(&app_id).is_err() || !entry.path().is_dir() {
                continue;
            }
            add(app_id, &entry.path());
        }
    }
    out
}

/// Find every Flatpak app that can act as a Discord RPC endpoint, plus any
/// custom application ID the user adds.
pub(crate) fn detect(custom: Option<&str>) -> Vec<RpcClient> {
    let runtime = runtime_dir();
    let installed = installed_apps();
    let live = live_sockets(&runtime);
    build_clients(&installed, &live, custom)
}

// ---------------------------------------------------------------------------
// Saved state
// ---------------------------------------------------------------------------

fn config_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME") {
        if !dir.is_empty() {
            return Some(PathBuf::from(dir).join("alyss-utilities"));
        }
    }
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config/alyss-utilities"))
}

fn systemd_user_dir() -> Option<PathBuf> {
    config_dir()
        .and_then(|dir| dir.parent().map(Path::to_path_buf))
        .map(|config| config.join("systemd/user"))
}

fn state_path() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join("discord-rpc.json"))
}

pub(crate) fn parse_state(text: &str) -> Option<(String, bool)> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let client = value.get("client")?.as_str()?.to_string();
    let custom = value.get("custom").and_then(|v| v.as_bool()).unwrap_or(false);
    Some((client, custom))
}

pub(crate) fn serialize_state(client: &str, custom: bool) -> String {
    serde_json::json!({ "client": client, "custom": custom }).to_string()
}

/// The client ID currently linked, if the user applied one before.
pub(crate) fn current_client() -> Option<String> {
    let text = fs::read_to_string(state_path()?).ok()?;
    parse_state(&text).map(|(client, _)| client)
}

fn save_state(client: &str, custom: bool) -> Result<(), String> {
    let path = state_path().ok_or("Could not find the user config folder.")?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("Could not create {}: {err}", parent.display()))?;
    }
    fs::write(&path, serialize_state(client, custom))
        .map_err(|err| format!("Could not write {}: {err}", path.display()))
}

// ---------------------------------------------------------------------------
// Persistence at login
// ---------------------------------------------------------------------------

pub(crate) const SERVICE_UNIT: &str = r#"[Unit]
Description=Relay the Discord RPC socket for Alyss Utilities

[Service]
Type=simple
ExecStart=__EXEC__ --discord-rpc-relay __CLIENT__
Restart=on-failure
RestartSec=2

[Install]
WantedBy=default.target
"#;

fn relay_running() -> bool {
    let Some(systemctl) = which("systemctl") else {
        return false;
    };
    Command::new(&systemctl)
        .args(["--user", "is-active", "--quiet", "alyss-discord-rpc.service"])
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn host_sockets_ready() -> bool {
    let runtime = runtime_dir();
    (0..IPC_SLOTS).all(|slot| {
        let path = runtime.join(format!("discord-ipc-{slot}"));
        fs::symlink_metadata(&path)
            .map(|meta| meta.file_type().is_socket())
            .unwrap_or(false)
    })
}

fn install_persistence(client: &str, restart: bool) -> Result<Vec<String>, String> {
    let mut warnings = Vec::new();
    let unit_dir = systemd_user_dir().ok_or("Could not find the systemd user folder.")?;
    fs::create_dir_all(&unit_dir)
        .map_err(|err| format!("Could not create {}: {err}", unit_dir.display()))?;
    let bin = which("alyss-utilities").unwrap_or_else(|| PathBuf::from("/usr/bin/alyss-utilities"));
    let unit_text = SERVICE_UNIT
        .replace("__EXEC__", &bin.display().to_string())
        .replace("__CLIENT__", client);
    let unit = unit_dir.join("alyss-discord-rpc.service");
    let unit_changed = fs::read_to_string(&unit)
        .map(|current| current != unit_text)
        .unwrap_or(true);
    fs::write(&unit, unit_text)
        .map_err(|err| format!("Could not write {}: {err}", unit.display()))?;
    let restart = restart || unit_changed;

    let systemctl = which("systemctl");
    let Some(systemctl) = systemctl else {
        warnings.push(
            "systemctl was not found. The relay works now, but it is not recreated at login."
                .to_string(),
        );
        return Ok(warnings);
    };
    let reload = Command::new(&systemctl)
        .args(["--user", "daemon-reload"])
        .output();
    match reload {
        Ok(out) if out.status.success() => {}
        Ok(out) => warnings.push(format!(
            "Could not reload the user services: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )),
        Err(err) => warnings.push(format!("Could not run systemctl: {err}")),
    }
    // Only recreate the relay sockets when the selected client changed.
    // Restarting the relay replaces the sockets, and Flatpak apps that are
    // already running keep the old (dead) socket bindings until they restart.
    if restart || !relay_running() {
        let _ = Command::new(&systemctl)
            .args(["--user", "stop", "alyss-discord-rpc.service"])
            .output();
    }
    let enable = Command::new(&systemctl)
        .args(["--user", "enable", "alyss-discord-rpc.service"])
        .output();
    match enable {
        Ok(out) if out.status.success() => {}
        Ok(out) => warnings.push(format!(
            "Could not enable the login service: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )),
        Err(err) => warnings.push(format!("Could not run systemctl: {err}")),
    }
    if restart || !relay_running() {
        let start = Command::new(&systemctl)
            .args(["--user", "start", "alyss-discord-rpc.service"])
            .output();
        match start {
            Ok(out) if out.status.success() => {}
            Ok(out) => warnings.push(format!(
                "Could not start the relay: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )),
            Err(err) => warnings.push(format!("Could not run systemctl: {err}")),
        }
    }
    Ok(warnings)
}

// ---------------------------------------------------------------------------
// Apply
// ---------------------------------------------------------------------------

fn remove_stale_host_sockets() {
    let runtime = runtime_dir();
    for slot in 0..IPC_SLOTS {
        let path = runtime.join(format!("discord-ipc-{slot}"));
        let _ = fs::remove_file(&path);
    }
}

/// Remove stale `discord-ipc-*` symlinks left inside Flatpak app runtime dirs
/// (they break bwrap's bind mounts). Applies to every installed app.
fn remove_stale_flatpak_symlinks() {
    let runtime = runtime_dir();
    for base in [runtime.join(".flatpak"), runtime.join("app")] {
        let Ok(entries) = fs::read_dir(&base) else {
            continue;
        };
        for entry in entries.flatten() {
            let run_dir = if base.ends_with(".flatpak") {
                entry.path().join("xdg-run")
            } else {
                entry.path()
            };
            let Ok(items) = fs::read_dir(&run_dir) else {
                continue;
            };
            for item in items.flatten() {
                let name = item.file_name().to_string_lossy().to_string();
                if name.starts_with("discord-ipc-") && item.path().is_symlink() {
                    let _ = fs::remove_file(item.path());
                }
            }
        }
    }
}

fn apply_overrides(client: &str, previous: Option<&str>) -> Result<(), String> {
    let flatpak = which("flatpak").unwrap_or_else(|| PathBuf::from("flatpak"));

    // Global: expose the relay sockets to every Flatpak app.
    let mut global_args: Vec<String> = vec!["override".into(), "--user".into()];
    for slot in 0..IPC_SLOTS {
        global_args.push(format!("--filesystem=xdg-run/discord-ipc-{slot}"));
    }
    let out = Command::new(&flatpak)
        .args(&global_args)
        .output()
        .map_err(|err| format!("Could not run flatpak: {err}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "flatpak override failed.".into()
        } else {
            format!("flatpak override failed: {stderr}")
        });
    }

    // Re-grant the previous client so it can see the relay again.
    if let Some(old) = previous {
        if old != client {
            let mut args: Vec<String> = vec!["override".into(), "--user".into()];
            for slot in 0..IPC_SLOTS {
                args.push(format!("--filesystem=xdg-run/discord-ipc-{slot}"));
            }
            args.push(old.to_string());
            let _ = Command::new(&flatpak).args(&args).output();
        }
    }

    // Prevent the selected client from conflicting with its own relay socket.
    let mut args: Vec<String> = vec!["override".into(), "--user".into()];
    for slot in 0..IPC_SLOTS {
        args.push(format!("--nofilesystem=xdg-run/discord-ipc-{slot}"));
    }
    args.push(client.to_string());
    let out = Command::new(&flatpak)
        .args(&args)
        .output()
        .map_err(|err| format!("Could not run flatpak: {err}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "flatpak override failed.".into()
        } else {
            format!("flatpak override failed: {stderr}")
        });
    }
    Ok(())
}

/// Point every Flatpak app to the Discord RPC socket of `client`.
///
/// Returns warnings for optional steps (the login service) that failed.
pub(crate) fn apply(client: &str) -> Result<Vec<String>, String> {
    let client = normalize_app_id(client)?;
    let previous = state_path()
        .and_then(|path| fs::read_to_string(path).ok())
        .and_then(|text| parse_state(&text));
    let previous_client = previous.map(|(id, _)| id);
    let previous_for_override = previous_client
        .as_deref()
        .filter(|id| *id != client);
    let same_client = previous_client.as_deref() == Some(client.as_str());

    apply_overrides(&client, previous_for_override)?;
    let restart = !(same_client && relay_running() && host_sockets_ready());
    let warnings = install_persistence(&client, restart)?;
    save_state(&client, !is_builtin(&client))?;
    Ok(warnings)
}

// ---------------------------------------------------------------------------
// Relay (universal: every app sees a real socket at the standard path)
// ---------------------------------------------------------------------------

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};

pub(crate) fn relay(client: &str) {
    let client = normalize_app_id(client).unwrap_or_else(|_| client.to_string());
    let runtime = runtime_dir();
    remove_stale_host_sockets();
    remove_stale_flatpak_symlinks();

    let mut threads = Vec::new();
    for slot in 0..IPC_SLOTS {
        let path = runtime.join(format!("discord-ipc-{slot}"));
        let _ = fs::remove_file(&path);
        let listener = match UnixListener::bind(&path) {
            Ok(l) => l,
            Err(_) => continue,
        };
        let client = client.clone();
        let runtime = runtime.clone();
        threads.push(std::thread::spawn(move || {
            for stream in listener.incoming() {
                if let Ok(app_side) = stream {
                    let client = client.clone();
                    let runtime = runtime.clone();
                    std::thread::spawn(move || {
                        proxy_one(app_side, &client, &runtime, slot);
                    });
                }
            }
        }));
    }
    for t in threads {
        let _ = t.join();
    }
}

fn proxy_one(mut app_side: UnixStream, client: &str, runtime: &Path, slot: usize) {
    let client_path = client_socket_path(runtime, client, slot);
    let Ok(mut client_side) = UnixStream::connect(&client_path) else {
        return;
    };
    let mut app_clone = match app_side.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let mut client_clone = match client_side.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let t1 = std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            match app_side.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if client_side.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
            }
        }
        // Close both ends so the Discord client does not keep a dead
        // connection open. Some RPC servers stall when that happens.
        let _ = app_side.shutdown(std::net::Shutdown::Both);
        let _ = client_side.shutdown(std::net::Shutdown::Both);
    });
    let t2 = std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            match client_clone.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if app_clone.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
            }
        }
        let _ = client_clone.shutdown(std::net::Shutdown::Both);
        let _ = app_clone.shutdown(std::net::Shutdown::Both);
    });
    let _ = t1.join();
    let _ = t2.join();
}

fn client_socket_path(runtime: &Path, client: &str, slot: usize) -> PathBuf {
    let layout = flatpak_layout(runtime);
    let dir = client_socket_dir(runtime, client, layout);
    dir.join(format!("discord-ipc-{slot}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_clients_cover_the_four_supported_ones() {
        let ids: Vec<&str> = BUILTIN_CLIENTS.iter().map(|(id, _)| *id).collect();
        assert_eq!(
            ids,
            vec![
                "org.equicord.equibop",
                "dev.vencord.Vesktop",
                "com.discordapp.Discord",
                "io.github.spacingbat3.webcord",
            ]
        );
    }

    #[test]
    fn validates_app_ids() {
        assert_eq!(
            normalize_app_id("  org.equicord.equibop ").unwrap(),
            "org.equicord.equibop"
        );
        assert_eq!(
            normalize_app_id("io.github.spacingbat3.webcord").unwrap(),
            "io.github.spacingbat3.webcord"
        );
        assert!(normalize_app_id("").is_err());
        assert!(normalize_app_id("equibop").is_err());
        assert!(normalize_app_id("org..bad").is_err());
        assert!(normalize_app_id(".org.bad").is_err());
        assert!(normalize_app_id("org.bad/../../x").is_err());
        assert!(normalize_app_id("org.bad name").is_err());
    }

    #[test]
    fn builds_clients_from_installed_apps_and_live_sockets() {
        let installed = vec![
            "org.equicord.equibop".to_string(),
            "io.github.nolight132.sonora".to_string(),
            "io.github.example.AnotherDiscordClient".to_string(),
        ];
        let live = vec![(
            "org.equicord.equibop".to_string(),
            PathBuf::from("/run/user/1000/.flatpak/org.equicord.equibop/xdg-run/discord-ipc-0"),
        )];
        let clients = build_clients(&installed, &live, None);

        // Four built-ins first.
        assert_eq!(&clients[0].app_id, "org.equicord.equibop");
        assert_eq!(&clients[0].name, "Equibop");
        assert_eq!(&clients[1].app_id, "dev.vencord.Vesktop");
        assert_eq!(&clients[2].app_id, "com.discordapp.Discord");
        assert_eq!(&clients[3].app_id, "io.github.spacingbat3.webcord");

        // Equibop is installed and has a live socket.
        assert!(clients[0].installed);
        assert!(clients[0].live);
        assert!(clients[0].builtin);
        assert!(clients[0].socket.is_some());

        // Vesktop is not installed and has no socket.
        assert!(!clients[1].installed);
        assert!(!clients[1].live);
        assert!(clients[1].builtin);

        // A non-client app (Sonora) is not listed.
        assert!(!clients.iter().any(|c| c.app_id == "io.github.nolight132.sonora"));

        // Another installed Discord client is found as a non-builtin entry.
        assert!(
            clients
                .iter()
                .any(|c| c.app_id == "io.github.example.AnotherDiscordClient" && !c.builtin)
        );
    }

    #[test]
    fn adds_a_custom_client_and_live_unknown_clients() {
        let live = vec![(
            "org.example.MyDiscord".to_string(),
            PathBuf::from("/run/user/1000/.flatpak/org.example.MyDiscord/xdg-run/discord-ipc-0"),
        )];
        let clients = build_clients(&[], &live, Some("org.example.Custom"));
        assert!(clients.iter().any(|c| c.app_id == "org.example.MyDiscord" && c.live));
        assert!(
            clients
                .iter()
                .any(|c| c.app_id == "org.example.Custom" && !c.builtin && !c.installed)
        );
        // The custom ID is not added twice.
        let clients = build_clients(
            &[],
            &[],
            Some("org.equicord.equibop"),
        );
        assert_eq!(
            clients
                .iter()
                .filter(|c| c.app_id == "org.equicord.equibop")
                .count(),
            1
        );
    }

    #[test]
    fn maps_socket_dirs_for_both_flatpak_layouts() {
        let runtime = Path::new("/run/user/1000");
        assert_eq!(
            client_socket_dir(runtime, "org.example.Client", FlatpakLayout::Private),
            PathBuf::from("/run/user/1000/.flatpak/org.example.Client/xdg-run")
        );
        assert_eq!(
            client_socket_dir(runtime, "org.example.Client", FlatpakLayout::Legacy),
            PathBuf::from("/run/user/1000/app/org.example.Client")
        );
    }

    #[test]
    fn state_round_trips() {
        let text = serialize_state("org.equicord.equibop", false);
        assert_eq!(
            parse_state(&text),
            Some(("org.equicord.equibop".to_string(), false))
        );
        let text = serialize_state("org.example.Custom", true);
        assert_eq!(
            parse_state(&text),
            Some(("org.example.Custom".to_string(), true))
        );
        assert_eq!(parse_state("not json"), None);
    }

    #[test]
    fn service_unit_runs_the_relay() {
        assert!(SERVICE_UNIT.contains("--discord-rpc-relay"));
        assert!(SERVICE_UNIT.contains("WantedBy=default.target"));
    }
}
