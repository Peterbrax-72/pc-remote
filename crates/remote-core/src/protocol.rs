//! Wire protocol (phone -> PC) and the pure mapping from messages to input commands.
//! No OS or network code here, so it is fully unit-testable.

use serde::{Deserialize, Serialize};

pub const MAX_TEXT_CHARS: usize = 512;
pub const MAX_MOVE: i32 = 3000;
pub const MAX_SCROLL: i32 = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Btn {
    #[default]
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PowerAction {
    Lock,
    Sleep,
    Shutdown,
    Restart,
    Cancel,
}

/// Every message the phone can send. `t` is the message type.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ClientMsg {
    Auth {
        #[serde(default)]
        pin: Option<String>,
        #[serde(default)]
        token: Option<String>,
        #[serde(default)]
        name: Option<String>,
    },
    Ping {
        #[serde(default)]
        ts: Option<f64>,
    },
    /// Relative mouse move in pixels.
    Move {
        dx: i32,
        dy: i32,
    },
    /// Absolute mouse position as a 0..1 fraction of the monitor being viewed.
    Abs {
        x: f32,
        y: f32,
    },
    Down {
        #[serde(default)]
        b: Btn,
    },
    Up {
        #[serde(default)]
        b: Btn,
    },
    Click {
        #[serde(default)]
        b: Btn,
        #[serde(default)]
        n: Option<u8>,
    },
    /// Wheel notches. dy > 0 scrolls down.
    Scroll {
        #[serde(default)]
        dx: i32,
        #[serde(default)]
        dy: i32,
    },
    Text {
        s: String,
    },
    Key {
        k: String,
        #[serde(default)]
        mods: Vec<String>,
    },
    Media {
        a: String,
    },
    Power {
        a: PowerAction,
    },
    View {
        on: bool,
        #[serde(default)]
        q: Option<u8>,
        #[serde(default)]
        w: Option<u32>,
        #[serde(default)]
        fps: Option<u8>,
        #[serde(default)]
        monitor: Option<usize>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mod {
    Ctrl,
    Shift,
    Alt,
    Win,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKey {
    VolUp,
    VolDown,
    Mute,
    PlayPause,
    Next,
    Prev,
    Stop,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyName {
    Enter,
    Backspace,
    Tab,
    Esc,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    Left,
    Right,
    Up,
    Down,
    Space,
    /// The Windows / Super key on its own.
    Win,
    F(u8),
    Char(char),
}

#[derive(Debug, Clone, PartialEq)]
pub enum InputCmd {
    Move { dx: i32, dy: i32 },
    MoveAbs { x: i32, y: i32 },
    Down(Btn),
    Up(Btn),
    Click(Btn, u8),
    Scroll { dx: i32, dy: i32 },
    Text(String),
    Key { key: KeyName, mods: Vec<Mod> },
    Media(MediaKey),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

pub fn parse_mod(s: &str) -> Option<Mod> {
    match s.to_ascii_lowercase().as_str() {
        "ctrl" | "control" => Some(Mod::Ctrl),
        "shift" => Some(Mod::Shift),
        "alt" => Some(Mod::Alt),
        "win" | "meta" | "super" | "cmd" => Some(Mod::Win),
        _ => None,
    }
}

pub fn parse_key(s: &str) -> Option<KeyName> {
    let lower = s.to_ascii_lowercase();
    Some(match lower.as_str() {
        "enter" | "return" => KeyName::Enter,
        "backspace" => KeyName::Backspace,
        "tab" => KeyName::Tab,
        "esc" | "escape" => KeyName::Esc,
        "delete" | "del" => KeyName::Delete,
        "home" => KeyName::Home,
        "end" => KeyName::End,
        "pageup" => KeyName::PageUp,
        "pagedown" => KeyName::PageDown,
        "left" => KeyName::Left,
        "right" => KeyName::Right,
        "up" => KeyName::Up,
        "down" => KeyName::Down,
        "space" => KeyName::Space,
        "win" | "meta" | "super" => KeyName::Win,
        other => {
            if let Some(n) = other.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
                if (1..=12).contains(&n) {
                    return Some(KeyName::F(n));
                }
            }
            let mut it = s.chars();
            match (it.next(), it.next()) {
                (Some(c), None) if !c.is_control() => KeyName::Char(c),
                _ => return None,
            }
        }
    })
}

pub fn parse_media(s: &str) -> Option<MediaKey> {
    Some(match s {
        "vol_up" => MediaKey::VolUp,
        "vol_down" => MediaKey::VolDown,
        "mute" => MediaKey::Mute,
        "play_pause" => MediaKey::PlayPause,
        "next" => MediaKey::Next,
        "prev" => MediaKey::Prev,
        "stop" => MediaKey::Stop,
        _ => return None,
    })
}

/// Map a client message to an input command, clamping every number.
/// Returns None for non-input messages or invalid input.
pub fn to_input(msg: &ClientMsg, rect: Option<Rect>) -> Option<InputCmd> {
    match msg {
        ClientMsg::Move { dx, dy } => Some(InputCmd::Move {
            dx: (*dx).clamp(-MAX_MOVE, MAX_MOVE),
            dy: (*dy).clamp(-MAX_MOVE, MAX_MOVE),
        }),
        ClientMsg::Abs { x, y } => {
            let r = rect?;
            if !x.is_finite() || !y.is_finite() || r.w == 0 || r.h == 0 {
                return None;
            }
            let fx = x.clamp(0.0, 1.0);
            let fy = y.clamp(0.0, 1.0);
            Some(InputCmd::MoveAbs {
                x: r.x + (fx * (r.w - 1) as f32).round() as i32,
                y: r.y + (fy * (r.h - 1) as f32).round() as i32,
            })
        }
        ClientMsg::Down { b } => Some(InputCmd::Down(*b)),
        ClientMsg::Up { b } => Some(InputCmd::Up(*b)),
        ClientMsg::Click { b, n } => Some(InputCmd::Click(*b, n.unwrap_or(1).clamp(1, 3))),
        ClientMsg::Scroll { dx, dy } => {
            let dx = (*dx).clamp(-MAX_SCROLL, MAX_SCROLL);
            let dy = (*dy).clamp(-MAX_SCROLL, MAX_SCROLL);
            if dx == 0 && dy == 0 {
                None
            } else {
                Some(InputCmd::Scroll { dx, dy })
            }
        }
        ClientMsg::Text { s } => {
            let clean: String = s
                .chars()
                .filter(|c| !c.is_control())
                .take(MAX_TEXT_CHARS)
                .collect();
            if clean.is_empty() {
                None
            } else {
                Some(InputCmd::Text(clean))
            }
        }
        ClientMsg::Key { k, mods } => {
            let key = parse_key(k)?;
            let mut m: Vec<Mod> = mods.iter().filter_map(|s| parse_mod(s)).collect();
            m.dedup();
            Some(InputCmd::Key { key, mods: m })
        }
        ClientMsg::Media { a } => parse_media(a).map(InputCmd::Media),
        _ => None,
    }
}

/// Screen-streaming settings for one connection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewSettings {
    pub on: bool,
    pub q: u8,
    pub w: u32,
    pub fps: u8,
    pub monitor: usize,
}

impl Default for ViewSettings {
    fn default() -> Self {
        Self {
            on: false,
            q: 55,
            w: 960,
            fps: 8,
            monitor: 0,
        }
    }
}

impl ViewSettings {
    pub fn apply(
        &mut self,
        on: bool,
        q: Option<u8>,
        w: Option<u32>,
        fps: Option<u8>,
        monitor: Option<usize>,
    ) {
        self.on = on;
        if let Some(q) = q {
            self.q = q.clamp(20, 90);
        }
        if let Some(w) = w {
            self.w = w.clamp(320, 1920);
        }
        if let Some(f) = fps {
            self.fps = f.clamp(1, 20);
        }
        if let Some(m) = monitor {
            self.monitor = m.min(15);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> ClientMsg {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn parses_basic_messages() {
        assert_eq!(
            parse(r#"{"t":"move","dx":3,"dy":-4}"#),
            ClientMsg::Move { dx: 3, dy: -4 }
        );
        assert_eq!(
            parse(r#"{"t":"click"}"#),
            ClientMsg::Click {
                b: Btn::Left,
                n: None
            }
        );
        assert_eq!(
            parse(r#"{"t":"click","b":"right","n":2}"#),
            ClientMsg::Click {
                b: Btn::Right,
                n: Some(2)
            }
        );
        assert_eq!(
            parse(r#"{"t":"power","a":"lock"}"#),
            ClientMsg::Power {
                a: PowerAction::Lock
            }
        );
        assert!(serde_json::from_str::<ClientMsg>(r#"{"t":"power","a":"explode"}"#).is_err());
        assert!(serde_json::from_str::<ClientMsg>(r#"{"t":"nope"}"#).is_err());
    }

    #[test]
    fn clamps_moves_and_scroll() {
        let c = to_input(
            &ClientMsg::Move {
                dx: 99999,
                dy: -99999,
            },
            None,
        )
        .unwrap();
        assert_eq!(
            c,
            InputCmd::Move {
                dx: MAX_MOVE,
                dy: -MAX_MOVE
            }
        );
        assert_eq!(to_input(&ClientMsg::Scroll { dx: 0, dy: 0 }, None), None);
        assert_eq!(
            to_input(&ClientMsg::Scroll { dx: 0, dy: 500 }, None),
            Some(InputCmd::Scroll {
                dx: 0,
                dy: MAX_SCROLL
            })
        );
        assert_eq!(
            to_input(
                &ClientMsg::Click {
                    b: Btn::Left,
                    n: Some(200)
                },
                None
            ),
            Some(InputCmd::Click(Btn::Left, 3))
        );
    }

    #[test]
    fn abs_needs_rect_and_maps_corners() {
        let r = Rect {
            x: 1920,
            y: 0,
            w: 1920,
            h: 1080,
        };
        assert_eq!(to_input(&ClientMsg::Abs { x: 0.5, y: 0.5 }, None), None);
        assert_eq!(
            to_input(&ClientMsg::Abs { x: 0.0, y: 0.0 }, Some(r)),
            Some(InputCmd::MoveAbs { x: 1920, y: 0 })
        );
        assert_eq!(
            to_input(&ClientMsg::Abs { x: 1.0, y: 1.0 }, Some(r)),
            Some(InputCmd::MoveAbs {
                x: 1920 + 1919,
                y: 1079
            })
        );
        assert_eq!(
            to_input(&ClientMsg::Abs { x: 5.0, y: -3.0 }, Some(r)),
            Some(InputCmd::MoveAbs {
                x: 1920 + 1919,
                y: 0
            })
        );
        assert_eq!(
            to_input(
                &ClientMsg::Abs {
                    x: f32::NAN,
                    y: 0.0
                },
                Some(r)
            ),
            None
        );
    }

    #[test]
    fn text_strips_control_chars_and_truncates() {
        let m = ClientMsg::Text {
            s: "he\u{0}llo\n\t".into(),
        };
        assert_eq!(to_input(&m, None), Some(InputCmd::Text("hello".into())));
        assert_eq!(to_input(&ClientMsg::Text { s: "\n\r".into() }, None), None);
        let long = ClientMsg::Text {
            s: "a".repeat(5000),
        };
        match to_input(&long, None) {
            Some(InputCmd::Text(t)) => assert_eq!(t.chars().count(), MAX_TEXT_CHARS),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn keys_and_mods() {
        assert_eq!(parse_key("Enter"), Some(KeyName::Enter));
        assert_eq!(parse_key("win"), Some(KeyName::Win));
        assert_eq!(parse_key("F5"), Some(KeyName::F(5)));
        assert_eq!(parse_key("f13"), None);
        assert_eq!(parse_key("c"), Some(KeyName::Char('c')));
        assert_eq!(parse_key("é"), Some(KeyName::Char('é')));
        assert_eq!(parse_key("ab"), None);
        assert_eq!(parse_key(""), None);
        let m = ClientMsg::Key {
            k: "c".into(),
            mods: vec!["CTRL".into(), "bogus".into(), "shift".into()],
        };
        assert_eq!(
            to_input(&m, None),
            Some(InputCmd::Key {
                key: KeyName::Char('c'),
                mods: vec![Mod::Ctrl, Mod::Shift]
            })
        );
        assert_eq!(
            to_input(&ClientMsg::Media { a: "vol_up".into() }, None),
            Some(InputCmd::Media(MediaKey::VolUp))
        );
        assert_eq!(to_input(&ClientMsg::Media { a: "x".into() }, None), None);
    }

    #[test]
    fn non_input_messages_map_to_none() {
        assert_eq!(to_input(&ClientMsg::Ping { ts: None }, None), None);
        assert_eq!(
            to_input(
                &ClientMsg::Power {
                    a: PowerAction::Lock
                },
                None
            ),
            None
        );
    }

    #[test]
    fn view_settings_clamp() {
        let mut v = ViewSettings::default();
        v.apply(true, Some(1), Some(10), Some(200), Some(99));
        assert_eq!(
            v,
            ViewSettings {
                on: true,
                q: 20,
                w: 320,
                fps: 20,
                monitor: 15
            }
        );
        v.apply(false, None, None, None, None);
        assert!(!v.on);
        assert_eq!(v.q, 20);
    }
}
