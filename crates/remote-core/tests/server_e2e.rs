//! End-to-end test of the real server with fake OS backends over a real WebSocket.

use futures_util::{SinkExt, StreamExt};
use remote_core::auth::Credentials;
use remote_core::backend::*;
use remote_core::protocol::*;
use remote_core::server;
use remote_core::shared::Shared;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

#[derive(Default)]
struct FakeInput(Mutex<Vec<InputCmd>>);
impl InputSink for FakeInput {
    fn send(&self, cmd: InputCmd) {
        self.0.lock().unwrap().push(cmd);
    }
}

#[derive(Default)]
struct FakeSystem(Mutex<Vec<String>>);
impl SystemActions for FakeSystem {
    fn power(&self, a: PowerAction) -> Result<(), String> {
        self.0.lock().unwrap().push(format!("{a:?}"));
        Ok(())
    }
}

struct FakeScreen;
impl ScreenSource for FakeScreen {
    fn monitors(&mut self) -> Vec<MonitorInfo> {
        vec![MonitorInfo {
            index: 0,
            name: "Fake".into(),
            w: 200,
            h: 100,
            primary: true,
        }]
    }
    fn grab(&mut self, _m: usize) -> Option<RawFrame> {
        let mut rgba = vec![0u8; 200 * 100 * 4];
        for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
            px.copy_from_slice(&[(i % 200) as u8, 90, 200, 255]);
        }
        Some(RawFrame {
            w: 200,
            h: 100,
            rgba,
            x: 1000,
            y: 500,
        })
    }
    fn cursor(&mut self) -> Option<(i32, i32)> {
        Some((1100, 550))
    }
}

struct Harness {
    port: u16,
    shared: Arc<Shared>,
    input: Arc<FakeInput>,
    system: Arc<FakeSystem>,
}

async fn start() -> Harness {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let shared = Arc::new(Shared::new(
        Credentials {
            pin: "123456".into(),
            token: "tok-abcdef".into(),
        },
        "TEST-PC".into(),
    ));
    let input = Arc::new(FakeInput::default());
    let system = Arc::new(FakeSystem::default());
    let backends = Backends {
        input: input.clone(),
        system: system.clone(),
        screen: Arc::new(|| Box::new(FakeScreen)),
    };
    let s = shared.clone();
    tokio::spawn(async move {
        let _ = server::serve(listener, s, backends).await;
    });
    // serve() stores the port before accepting
    for _ in 0..100 {
        if shared.port() != 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    Harness {
        port: shared.port(),
        shared,
        input,
        system,
    }
}

async fn connect(h: &Harness) -> Ws {
    connect_async(format!("ws://127.0.0.1:{}/ws", h.port))
        .await
        .unwrap()
        .0
}

async fn send(ws: &mut Ws, v: Value) {
    ws.send(Message::Text(v.to_string().into())).await.unwrap();
}

/// Next JSON text message matching `t`, skipping frames and other messages.
async fn recv_t(ws: &mut Ws, t: &str) -> Value {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Text(s))) => {
                    let v: Value = serde_json::from_str(s.as_str()).unwrap();
                    if v["t"] == t {
                        return v;
                    }
                }
                Some(Ok(_)) => {}
                other => panic!("socket ended waiting for {t}: {other:?}"),
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {t}"))
}

async fn recv_binary(ws: &mut Ws) -> Vec<u8> {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Binary(b))) => return b.to_vec(),
                Some(Ok(_)) => {}
                other => panic!("socket ended waiting for frame: {other:?}"),
            }
        }
    })
    .await
    .expect("timed out waiting for a frame")
}

async fn login(h: &Harness) -> Ws {
    let mut ws = connect(h).await;
    send(
        &mut ws,
        json!({"t": "auth", "pin": "123456", "name": "Test Phone"}),
    )
    .await;
    let hello = recv_t(&mut ws, "hello").await;
    assert_eq!(hello["host"], "TEST-PC");
    assert_eq!(hello["monitors"][0]["w"], 200);
    ws
}

async fn wait_for(mut cond: impl FnMut() -> bool) {
    for _ in 0..200 {
        if cond() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("condition not met in time");
}

#[tokio::test]
async fn rejects_bad_pin_and_rate_limits() {
    let h = start().await;
    for _ in 0..5 {
        let mut ws = connect(&h).await;
        send(&mut ws, json!({"t": "auth", "pin": "000000"})).await;
        assert_eq!(recv_t(&mut ws, "error").await["code"], "auth");
    }
    // Sixth attempt is blocked even with the right PIN.
    let mut ws = connect(&h).await;
    send(&mut ws, json!({"t": "auth", "pin": "123456"})).await;
    assert_eq!(recv_t(&mut ws, "error").await["code"], "rate_limited");
}

#[tokio::test]
async fn non_auth_first_message_is_rejected() {
    let h = start().await;
    let mut ws = connect(&h).await;
    send(&mut ws, json!({"t": "move", "dx": 5, "dy": 5})).await;
    assert_eq!(recv_t(&mut ws, "error").await["code"], "auth");
    assert!(h.input.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn token_login_registers_client_and_forwards_input() {
    let h = start().await;
    let mut ws = connect(&h).await;
    send(
        &mut ws,
        json!({"t": "auth", "token": "tok-abcdef", "name": "Pixel 8"}),
    )
    .await;
    recv_t(&mut ws, "hello").await;
    assert_eq!(h.shared.client_list()[0].name, "Pixel 8");

    send(&mut ws, json!({"t": "move", "dx": 7, "dy": -3})).await;
    send(&mut ws, json!({"t": "click", "b": "right"})).await;
    send(&mut ws, json!({"t": "text", "s": "hello"})).await;
    send(&mut ws, json!({"t": "key", "k": "c", "mods": ["ctrl"]})).await;
    send(&mut ws, json!({"t": "scroll", "dy": 2})).await;
    send(&mut ws, json!({"t": "media", "a": "mute"})).await;
    send(&mut ws, json!({"t": "ping", "ts": 42.0})).await;
    assert_eq!(recv_t(&mut ws, "pong").await["ts"], 42.0);

    let got = h.input.0.lock().unwrap().clone();
    assert_eq!(
        got,
        vec![
            InputCmd::Move { dx: 7, dy: -3 },
            InputCmd::Click(Btn::Right, 1),
            InputCmd::Text("hello".into()),
            InputCmd::Key {
                key: KeyName::Char('c'),
                mods: vec![Mod::Ctrl]
            },
            InputCmd::Scroll { dx: 0, dy: 2 },
            InputCmd::Media(MediaKey::Mute),
        ]
    );

    drop(ws);
    wait_for(|| h.shared.client_list().is_empty()).await;
}

#[tokio::test]
async fn streams_jpeg_frames_cursor_and_maps_absolute_touch() {
    let h = start().await;
    let mut ws = login(&h).await;

    // Absolute input is ignored until a frame has told the server which monitor is shown.
    send(&mut ws, json!({"t": "abs", "x": 0.5, "y": 0.5})).await;
    send(
        &mut ws,
        json!({"t": "view", "on": true, "q": 60, "w": 320, "fps": 20}),
    )
    .await;
    let jpg = recv_binary(&mut ws).await;
    assert_eq!(&jpg[..2], &[0xFF, 0xD8]);
    let img = image::load_from_memory_with_format(&jpg, image::ImageFormat::Jpeg).unwrap();
    assert_eq!((img.width(), img.height()), (200, 100)); // below the 320px minimum width: not upscaled

    let cur = recv_t(&mut ws, "cursor").await;
    assert!((cur["x"].as_f64().unwrap() - 0.5).abs() < 1e-6);
    assert!((cur["y"].as_f64().unwrap() - 0.5).abs() < 1e-6);

    send(&mut ws, json!({"t": "abs", "x": 1.0, "y": 0.0})).await;
    wait_for(|| {
        h.input
            .0
            .lock()
            .unwrap()
            .iter()
            .any(|c| matches!(c, InputCmd::MoveAbs { .. }))
    })
    .await;
    let cmds = h.input.0.lock().unwrap().clone();
    assert_eq!(
        cmds,
        vec![InputCmd::MoveAbs {
            x: 1000 + 199,
            y: 500
        }]
    );

    // Unchanged screen: no endless identical frames.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut extra = 0;
    while let Ok(Some(Ok(m))) = tokio::time::timeout(Duration::from_millis(200), ws.next()).await {
        if matches!(m, Message::Binary(_)) {
            extra += 1;
        }
    }
    assert_eq!(extra, 0, "static screen should not be re-sent");

    // Turning view off then on again sends a fresh frame.
    send(&mut ws, json!({"t": "view", "on": false})).await;
    tokio::time::sleep(Duration::from_millis(250)).await;
    send(&mut ws, json!({"t": "view", "on": true})).await;
    recv_binary(&mut ws).await;
}

#[tokio::test]
async fn control_permission_is_enforced_live() {
    let h = start().await;
    let mut ws = login(&h).await;
    h.shared.allow_control.store(false, Ordering::Relaxed);

    send(&mut ws, json!({"t": "move", "dx": 1, "dy": 1})).await;
    assert_eq!(recv_t(&mut ws, "denied").await["what"], "control");
    send(&mut ws, json!({"t": "power", "a": "lock"})).await;
    assert_eq!(recv_t(&mut ws, "denied").await["what"], "control");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(h.input.0.lock().unwrap().is_empty());
    assert!(h.system.0.lock().unwrap().is_empty());

    h.shared.allow_control.store(true, Ordering::Relaxed);
    send(&mut ws, json!({"t": "power", "a": "lock"})).await;
    assert_eq!(recv_t(&mut ws, "power_result").await["ok"], true);
    assert_eq!(h.system.0.lock().unwrap().clone(), vec!["Lock".to_string()]);

    h.shared.allow_view.store(false, Ordering::Relaxed);
    send(&mut ws, json!({"t": "view", "on": true})).await;
    assert_eq!(recv_t(&mut ws, "denied").await["what"], "view");
}

#[tokio::test]
async fn resetting_credentials_disconnects_clients_and_invalidates_old_pin() {
    let h = start().await;
    let mut ws = login(&h).await;
    let fresh = h.shared.reset_credentials();
    assert_ne!(fresh.token, "tok-abcdef");
    assert_eq!(recv_t(&mut ws, "error").await["code"], "reset");

    let mut ws2 = connect(&h).await;
    send(&mut ws2, json!({"t": "auth", "pin": "123456"})).await;
    // 1-in-a-million the new random PIN is also 123456; treat that as a pass.
    if fresh.pin != "123456" {
        assert_eq!(recv_t(&mut ws2, "error").await["code"], "auth");
    }
}

#[tokio::test]
async fn serves_controller_page_over_http() {
    let h = start().await;
    for path in ["/", "/controller.js", "/controller.css", "/health"] {
        let mut s = TcpStream::connect(("127.0.0.1", h.port)).await.unwrap();
        s.write_all(
            format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").as_bytes(),
        )
        .await
        .unwrap();
        let mut buf = Vec::new();
        s.read_to_end(&mut buf).await.unwrap();
        let head = String::from_utf8_lossy(&buf[..buf.len().min(40)]).to_string();
        assert!(head.starts_with("HTTP/1.1 200"), "{path}: {head}");
    }
}
