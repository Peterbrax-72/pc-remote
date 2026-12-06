//! PC Remote shell.
//! Desktop: runs the control server and shows the pairing window.
//! Android: a webview that loads ui/controller.html (the phone controller).

#[cfg(desktop)]
mod desktop;

#[cfg(mobile)]
#[tauri::command]
fn platform() -> &'static str {
    "mobile"
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(desktop)]
    let builder = desktop::init(builder);
    #[cfg(mobile)]
    let builder = builder.invoke_handler(tauri::generate_handler![platform]);
    builder
        .run(tauri::generate_context!())
        .expect("error while running PC Remote");
}
