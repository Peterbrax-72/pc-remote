//! Desktop-only: starts the control server and exposes pairing commands to the window.

use remote_core::auth::Credentials;
use remote_core::net;
use remote_core::shared::{ClientInfo, Shared};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tauri::{Manager, State};

const PREFERRED_PORT: u16 = 8765;

pub struct Handle {
    shared: Arc<Shared>,
    file: PathBuf,
}

#[derive(Serialize)]
struct PairingInfo {
    host: String,
    port: u16,
    pin: String,
    token: String,
    ips: Vec<String>,
    /// One pairing URL per LAN address; the first is the best guess and goes into the QR code.
    urls: Vec<String>,
}

fn load_or_create(file: &Path) -> Credentials {
    if let Ok(s) = fs::read_to_string(file) {
        if let Ok(c) = serde_json::from_str::<Credentials>(&s) {
            if c.pin.len() == 6 && c.token.len() >= 16 {
                return c;
            }
        }
    }
    let c = Credentials::generate();
    save(file, &c);
    c
}

fn save(file: &Path, c: &Credentials) {
    if let Ok(s) = serde_json::to_string(c) {
        let _ = fs::write(file, s);
    }
}

fn pairing(shared: &Shared) -> PairingInfo {
    let creds = shared.credentials();
    let port = shared.port();
    let ips: Vec<String> = net::lan_ips().iter().map(|ip| ip.to_string()).collect();
    let urls = ips
        .iter()
        .map(|ip| format!("http://{ip}:{port}/?t={}", creds.token))
        .collect();
    PairingInfo {
        host: shared.host_name.clone(),
        port,
        pin: creds.pin,
        token: creds.token,
        ips,
        urls,
    }
}

#[tauri::command]
fn platform() -> &'static str {
    "desktop"
}

#[tauri::command]
fn pairing_info(h: State<Handle>) -> PairingInfo {
    pairing(&h.shared)
}

#[tauri::command]
fn reset_credentials(h: State<Handle>) -> PairingInfo {
    let fresh = h.shared.reset_credentials();
    save(&h.file, &fresh);
    pairing(&h.shared)
}

#[tauri::command]
fn set_permissions(h: State<Handle>, control: bool, view: bool) {
    h.shared.allow_control.store(control, Ordering::Relaxed);
    h.shared.allow_view.store(view, Ordering::Relaxed);
}

#[tauri::command]
fn list_clients(h: State<Handle>) -> Vec<ClientInfo> {
    h.shared.client_list()
}

#[tauri::command]
fn qr_svg(text: String) -> Result<String, String> {
    if text.len() > 600 {
        return Err("text too long".into());
    }
    net::qr_svg(&text)
}

/// Opens an https link in the default browser (used by "Get Mobile App").
#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    let safe = url.starts_with("https://")
        && url.len() < 300
        && url
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-._~:/?#@!$'()*+,;=%".contains(c));
    if !safe {
        return Err("refusing to open this link".into());
    }
    #[cfg(windows)]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("rundll32");
        c.args(["url.dll,FileProtocolHandler", &url])
            .creation_flags(0x0800_0000);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("open");
        c.arg(&url);
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        c.arg(&url);
        c
    };
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

pub fn init(builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    builder
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            let _ = fs::create_dir_all(&dir);
            let file = dir.join("pairing.json");
            let creds = load_or_create(&file);
            let shared = Arc::new(Shared::new(creds, remote_core::stats::host_name()));
            app.manage(Handle {
                shared: shared.clone(),
                file,
            });

            let backends = remote_core::os::backends();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = remote_core::server::run(shared, backends, PREFERRED_PORT).await {
                    eprintln!("PC Remote server stopped: {e}");
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            platform,
            pairing_info,
            reset_credentials,
            set_permissions,
            list_clients,
            qr_svg,
            open_url
        ])
}
