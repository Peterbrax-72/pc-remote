//! Traits that separate the server from the OS, so the server can be tested with fakes.

use crate::protocol::{InputCmd, PowerAction};
use serde::Serialize;
use std::sync::Arc;

/// One captured frame of a monitor (RGBA, 4 bytes per pixel).
pub struct RawFrame {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
    /// Top-left of this monitor on the virtual desktop.
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Debug, Serialize)]
pub struct MonitorInfo {
    pub index: usize,
    pub name: String,
    pub w: u32,
    pub h: u32,
    pub primary: bool,
}

/// Created inside the capture thread (OS capture handles are often not Send).
pub trait ScreenSource {
    fn monitors(&mut self) -> Vec<MonitorInfo>;
    fn grab(&mut self, monitor: usize) -> Option<RawFrame>;
    /// Mouse position in virtual-desktop pixels.
    fn cursor(&mut self) -> Option<(i32, i32)>;
}

pub trait InputSink: Send + Sync {
    fn send(&self, cmd: InputCmd);
}

pub trait SystemActions: Send + Sync {
    fn power(&self, action: PowerAction) -> Result<(), String>;
}

pub type ScreenFactory = Arc<dyn Fn() -> Box<dyn ScreenSource> + Send + Sync>;

#[derive(Clone)]
pub struct Backends {
    pub input: Arc<dyn InputSink>,
    pub system: Arc<dyn SystemActions>,
    pub screen: ScreenFactory,
}
