# PC Remote

Use your phone as a **touchpad / mouse, keyboard, live monitor and touch screen** for your PC, and see the PC's state (CPU, memory, disk, busiest programs) with lock / sleep / restart / shut down.

- **PC app** (Windows, Tauri v2): shows a pairing QR + PIN and a **Get Mobile App** button at the top.
- **Phone app** (Android, same Tauri project): scan the QR (or type address + PIN) and control the PC over your Wi-Fi.
- The phone controller is also served by the PC itself, so any phone browser on the same Wi-Fi can open the QR link and work without installing anything.

```
Phone (Android app or browser)  <--ws:// on your Wi-Fi-->  PC app (axum server, port 8765)
   touch / keys / view requests                              enigo (mouse+keys) · xcap (screen) · sysinfo
```

## Layout

| Path | What |
|---|---|
| `crates/remote-core` | Protocol, auth, server, JPEG streaming, stats, QR. OS code is behind the `os` feature. Fully tested. |
| `src-tauri` | Tauri shell. Desktop: starts the server + pairing window. Android: webview for the controller. |
| `ui/` | `index.html` (PC window), `controller.html` (phone UI), `config.js` (Get Mobile App link) |
| `store/` | `build-msix.ps1` + manifest (Microsoft Store), `android/patch-android.py`, `bump-version.py` |
| `.github/workflows` | `windows-installer.yml` (tests, .exe installer, .msix) and `android-apk.yml` |

## One-time GitHub setup

1. Push this folder to a GitHub repo. In **Settings → Actions → General → Workflow permissions** choose *Read and write*.
2. **Settings → Secrets and variables → Actions → Variables** (from Partner Center → *Product identity*, copied exactly):
   `MSIX_IDENTITY_NAME`, `MSIX_PUBLISHER`, `MSIX_PUBLISHER_DISPLAY` (optional `MSIX_APP_DISPLAY_NAME`).
3. Optional, for an Android key that can update installs: secrets `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`. Without them a throwaway key is used.
4. Change `identifier` in `src-tauri/tauri.conf.json` (`com.pcremote.app`) to your own reverse-domain id before publishing.

## Release

```
python3 store/bump-version.py 0.1.0     # every Store upload needs a higher version
git add . && git commit -m "release" && git tag v0.1.0 && git push --tags
```

The tag builds both workflows and attaches `PC-Remote-Setup.exe` and `PC-Remote-Android.apk` to the release.
CI rewrites `ui/config.js` so **Get Mobile App** points to
`https://github.com/<you>/<repo>/releases/latest/download/PC-Remote-Android.apk`.
Download `PC-Remote-MSIX` from the workflow run and upload the `.msix` in Partner Center (unsigned is correct).

## Using it

1. Install the PC app, open it. Click **Get Mobile App** (QR or link) and install the Android app.
2. Phone on the same Wi-Fi → open the app → **Scan QR from your PC** (or type address + PIN).
3. Tabs: **Touchpad** (1 finger move, tap = click, tap-and-hold = drag, 2 fingers scroll, 2-finger tap = right click) · **Keyboard** (typing, Ctrl/Alt/Shift/Win, shortcuts, media keys, F-keys) · **Screen** (live view; *Direct* touch = your finger is the mouse, *Pad* = relative; quality/fps/monitor) · **PC** (stats + power).
4. On the PC, switches control what a phone may do; **New PIN & QR** disconnects everyone.

## Develop and test

```
npm ci
cargo test -p remote-core --no-default-features        # 23 tests incl. a real WebSocket end-to-end test
cargo run  -p remote-core --no-default-features --example demo_server
#  -> prints a URL; open it in a phone/desktop browser. Input is printed, not injected.
npm run tauri dev                                       # real desktop app (Windows)
```

## Security notes

- Traffic is plain `ws://` on your LAN: use only on networks you trust. Pairing needs the PIN or QR token; 5 wrong tries lock an address for 60 s; **New PIN & QR** invalidates all phones.
- A phone with access can control the PC and see its screen. Keep the *Control* / *See screen* switches off when you don't need them.
- Windows blocks injected input into elevated (admin / UAC) windows unless PC Remote itself runs as administrator.
- The first run triggers a Windows Firewall prompt: allow **Private networks**.
- Store review: the app captures the screen and injects input, so describe that in the listing and provide a privacy policy.

## Not verified yet (needs your machines)

The sandbox is Linux without Windows/Android toolchains, so these were **not** run: the Windows build, MSIX packaging, the Android build and APK signing, real mouse/keyboard injection and screen capture (`os.rs`, written against enigo 0.6 / xcap 0.9 and checked against their source, not compiled), camera QR scanning inside the Android WebView, and the Tauri window itself. Tested: protocol/auth/server (unit + end-to-end), both web UIs in headless Chrome with touch emulation, the Android manifest patch, and the version bump script. If a workflow step fails, send me the red error lines and I'll fix it.
"# pc-remote" 
