//! Dev tool: runs the real server with FAKE input/screen so the phone UI can be tried
//! (or tested) in any browser without touching your PC.
//!   cargo run -p remote-core --no-default-features --example demo_server
//! Prints the pairing URL; input commands are printed instead of injected.

use remote_core::auth::Credentials;
use remote_core::backend::*;
use remote_core::protocol::{InputCmd, PowerAction};
use remote_core::server;
use remote_core::shared::Shared;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

struct PrintInput;
impl InputSink for PrintInput {
    fn send(&self, cmd: InputCmd) {
        println!("INPUT {cmd:?}");
    }
}
struct PrintSystem;
impl SystemActions for PrintSystem {
    fn power(&self, a: PowerAction) -> Result<(), String> {
        println!("POWER {a:?}");
        Ok(())
    }
}

static TICK: AtomicU32 = AtomicU32::new(0);

struct Demo;
impl ScreenSource for Demo {
    fn monitors(&mut self) -> Vec<MonitorInfo> {
        vec![
            MonitorInfo {
                index: 0,
                name: "Demo 1".into(),
                w: 640,
                h: 360,
                primary: true,
            },
            MonitorInfo {
                index: 1,
                name: "Demo 2".into(),
                w: 640,
                h: 360,
                primary: false,
            },
        ]
    }
    fn grab(&mut self, monitor: usize) -> Option<RawFrame> {
        let t = TICK.fetch_add(1, Ordering::Relaxed);
        let (w, h) = (640u32, 360u32);
        let mut rgba = vec![255u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                rgba[i] = (x * 255 / w) as u8;
                rgba[i + 1] = (y * 255 / h) as u8;
                rgba[i + 2] = if monitor == 0 { 180 } else { 40 };
                if (x + t * 6) % 80 < 6 {
                    rgba[i..i + 3].copy_from_slice(&[255, 255, 255]);
                }
            }
        }
        Some(RawFrame {
            w,
            h,
            rgba,
            x: 0,
            y: 0,
        })
    }
    fn cursor(&mut self) -> Option<(i32, i32)> {
        Some((320, 180))
    }
}

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let creds = Credentials {
        pin: "123456".into(),
        token: "demo-token-0123456789abcdef".into(),
    };
    let shared = Arc::new(Shared::new(creds.clone(), "DEMO-PC".into()));
    let backends = Backends {
        input: Arc::new(PrintInput),
        system: Arc::new(PrintSystem),
        screen: Arc::new(|| Box::new(Demo)),
    };
    let listener = server::bind(8765).await?;
    let port = listener.local_addr()?.port();
    println!(
        "READY http://127.0.0.1:{port}/?t={} (PIN {})",
        creds.token, creds.pin
    );
    server::serve(listener, shared, backends).await
}
