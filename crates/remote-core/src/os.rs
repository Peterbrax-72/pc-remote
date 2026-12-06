//! Real OS backends: mouse/keyboard injection (enigo), screen capture (xcap), power actions.

use crate::backend::{Backends, InputSink, MonitorInfo, RawFrame, ScreenSource, SystemActions};
use crate::protocol::{Btn, InputCmd, KeyName, MediaKey, Mod, PowerAction};
use enigo::{Axis, Button, Coordinate, Direction, Enigo, Key, Keyboard, Mouse, Settings};
use std::process::Command;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub fn backends() -> Backends {
    Backends {
        input: Arc::new(OsInput::new()),
        system: Arc::new(OsSystem),
        screen: Arc::new(|| Box::new(OsScreen::new())),
    }
}

// ---------------------------------------------------------------- input

/// All input is injected from one dedicated thread that owns the Enigo handle.
pub struct OsInput {
    tx: Mutex<Sender<InputCmd>>,
}

impl OsInput {
    pub fn new() -> Self {
        let (tx, rx) = channel::<InputCmd>();
        let _ = std::thread::Builder::new()
            .name("input".into())
            .spawn(move || {
                let mut enigo = match Enigo::new(&Settings::default()) {
                    Ok(e) => e,
                    Err(e) => {
                        eprintln!("PC Remote: cannot start input injection: {e}");
                        return;
                    }
                };
                for cmd in rx {
                    if let Err(e) = apply(&mut enigo, cmd) {
                        eprintln!("PC Remote: input error: {e}");
                    }
                }
            });
        Self { tx: Mutex::new(tx) }
    }
}

impl Default for OsInput {
    fn default() -> Self {
        Self::new()
    }
}

impl InputSink for OsInput {
    fn send(&self, cmd: InputCmd) {
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(cmd);
        }
    }
}

fn button(b: Btn) -> Button {
    match b {
        Btn::Left => Button::Left,
        Btn::Right => Button::Right,
        Btn::Middle => Button::Middle,
    }
}

fn modifier_key(m: Mod) -> Key {
    match m {
        Mod::Ctrl => Key::Control,
        Mod::Shift => Key::Shift,
        Mod::Alt => Key::Alt,
        Mod::Win => Key::Meta,
    }
}

fn named_key(k: &KeyName) -> Key {
    match k {
        KeyName::Enter => Key::Return,
        KeyName::Backspace => Key::Backspace,
        KeyName::Tab => Key::Tab,
        KeyName::Esc => Key::Escape,
        KeyName::Delete => Key::Delete,
        KeyName::Home => Key::Home,
        KeyName::End => Key::End,
        KeyName::PageUp => Key::PageUp,
        KeyName::PageDown => Key::PageDown,
        KeyName::Left => Key::LeftArrow,
        KeyName::Right => Key::RightArrow,
        KeyName::Up => Key::UpArrow,
        KeyName::Down => Key::DownArrow,
        KeyName::Space => Key::Space,
        KeyName::Win => Key::Meta,
        KeyName::F(n) => match n {
            1 => Key::F1,
            2 => Key::F2,
            3 => Key::F3,
            4 => Key::F4,
            5 => Key::F5,
            6 => Key::F6,
            7 => Key::F7,
            8 => Key::F8,
            9 => Key::F9,
            10 => Key::F10,
            11 => Key::F11,
            _ => Key::F12,
        },
        KeyName::Char(c) => Key::Unicode(*c),
    }
}

fn media_key(m: MediaKey) -> Key {
    match m {
        MediaKey::VolUp => Key::VolumeUp,
        MediaKey::VolDown => Key::VolumeDown,
        MediaKey::Mute => Key::VolumeMute,
        MediaKey::PlayPause => Key::MediaPlayPause,
        MediaKey::Next => Key::MediaNextTrack,
        MediaKey::Prev => Key::MediaPrevTrack,
        MediaKey::Stop => Key::MediaStop,
    }
}

fn apply(e: &mut Enigo, cmd: InputCmd) -> enigo::InputResult<()> {
    match cmd {
        InputCmd::Move { dx, dy } => e.move_mouse(dx, dy, Coordinate::Rel),
        InputCmd::MoveAbs { x, y } => e.move_mouse(x, y, Coordinate::Abs),
        InputCmd::Down(b) => e.button(button(b), Direction::Press),
        InputCmd::Up(b) => e.button(button(b), Direction::Release),
        InputCmd::Click(b, n) => {
            for _ in 0..n.clamp(1, 3) {
                e.button(button(b), Direction::Click)?;
            }
            Ok(())
        }
        InputCmd::Scroll { dx, dy } => {
            if dy != 0 {
                e.scroll(dy, Axis::Vertical)?;
            }
            if dx != 0 {
                e.scroll(dx, Axis::Horizontal)?;
            }
            Ok(())
        }
        InputCmd::Text(s) => e.text(&s),
        InputCmd::Key { key, mods } => {
            let mut pressed: Vec<Key> = Vec::new();
            let mut result = Ok(());
            for m in &mods {
                let k = modifier_key(*m);
                match e.key(k, Direction::Press) {
                    Ok(()) => pressed.push(k),
                    Err(err) => {
                        result = Err(err);
                        break;
                    }
                }
            }
            if result.is_ok() {
                result = e.key(named_key(&key), Direction::Click);
            }
            // Always release what we pressed, in reverse order.
            for k in pressed.into_iter().rev() {
                let _ = e.key(k, Direction::Release);
            }
            result
        }
        InputCmd::Media(m) => e.key(media_key(m), Direction::Click),
    }
}

// --------------------------------------------------------------- screen

pub struct OsScreen {
    monitors: Vec<xcap::Monitor>,
    refreshed: Option<Instant>,
    enigo: Option<Enigo>,
}

impl OsScreen {
    pub fn new() -> Self {
        Self {
            monitors: Vec::new(),
            refreshed: None,
            enigo: None,
        }
    }

    /// Primary monitor first, then the rest in OS order. Re-listed every few seconds for hot-plug.
    fn refresh(&mut self) {
        let stale = self
            .refreshed
            .map(|t| t.elapsed() > Duration::from_secs(3))
            .unwrap_or(true);
        if !stale {
            return;
        }
        self.refreshed = Some(Instant::now());
        if let Ok(mut all) = xcap::Monitor::all() {
            all.sort_by_key(|m| !m.is_primary().unwrap_or(false));
            self.monitors = all;
        }
    }
}

impl Default for OsScreen {
    fn default() -> Self {
        Self::new()
    }
}

impl ScreenSource for OsScreen {
    fn monitors(&mut self) -> Vec<MonitorInfo> {
        self.refresh();
        self.monitors
            .iter()
            .enumerate()
            .map(|(i, m)| MonitorInfo {
                index: i,
                name: m.name().unwrap_or_else(|_| format!("Display {}", i + 1)),
                w: m.width().unwrap_or(0),
                h: m.height().unwrap_or(0),
                primary: m.is_primary().unwrap_or(false),
            })
            .collect()
    }

    fn grab(&mut self, monitor: usize) -> Option<RawFrame> {
        self.refresh();
        let m = self
            .monitors
            .get(monitor)
            .or_else(|| self.monitors.first())?;
        let img = m.capture_image().ok()?;
        Some(RawFrame {
            w: img.width(),
            h: img.height(),
            x: m.x().unwrap_or(0),
            y: m.y().unwrap_or(0),
            rgba: img.into_raw(),
        })
    }

    fn cursor(&mut self) -> Option<(i32, i32)> {
        if self.enigo.is_none() {
            self.enigo = Enigo::new(&Settings::default()).ok();
        }
        self.enigo.as_ref()?.location().ok()
    }
}

// --------------------------------------------------------------- power

pub struct OsSystem;

#[cfg(windows)]
fn run(program: &str, args: &[&str]) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    Command::new(program)
        .args(args)
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(not(windows))]
fn run(program: &str, args: &[&str]) -> Result<(), String> {
    Command::new(program)
        .args(args)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

impl SystemActions for OsSystem {
    fn power(&self, action: PowerAction) -> Result<(), String> {
        #[cfg(windows)]
        {
            match action {
                PowerAction::Lock => run("rundll32.exe", &["user32.dll,LockWorkStation"]),
                PowerAction::Sleep => {
                    run("rundll32.exe", &["powrprof.dll,SetSuspendState", "0,1,0"])
                }
                // 30 s grace so the action can be cancelled from the phone.
                PowerAction::Shutdown => run("shutdown", &["/s", "/t", "30"]),
                PowerAction::Restart => run("shutdown", &["/r", "/t", "30"]),
                PowerAction::Cancel => run("shutdown", &["/a"]),
            }
        }
        #[cfg(not(windows))]
        {
            match action {
                PowerAction::Lock => run("loginctl", &["lock-session"]),
                PowerAction::Sleep => run("systemctl", &["suspend"]),
                PowerAction::Shutdown => run("shutdown", &["-h", "+1"]),
                PowerAction::Restart => run("shutdown", &["-r", "+1"]),
                PowerAction::Cancel => run("shutdown", &["-c"]),
            }
        }
    }
}
