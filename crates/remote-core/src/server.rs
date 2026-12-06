//! HTTP + WebSocket server. Serves the phone controller page and the control socket.
//!
//! Auth is in-band: the first WebSocket message must be {"t":"auth", pin|token, name}.
//! Binary server messages are JPEG screen frames; text messages are JSON.

use crate::backend::{Backends, ScreenFactory};
use crate::encode;
use crate::protocol::{to_input, ClientMsg, Rect, ViewSettings};
use crate::shared::{ClientInfo, Shared};
use crate::stats::{self, StatsSnapshot};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio::sync::mpsc::error::TrySendError;

pub struct ServerCtx {
    pub shared: Arc<Shared>,
    pub backends: Backends,
    pub stats: Arc<RwLock<StatsSnapshot>>,
}

const INDEX_HTML: &str = include_str!("../../../ui/controller.html");
const CONTROLLER_JS: &str = include_str!("../../../ui/controller.js");
const CONTROLLER_CSS: &str = include_str!("../../../ui/controller.css");
const JSQR_JS: &str = include_str!("../../../ui/vendor/jsQR.js");

fn asset(content_type: &'static str, body: &'static str) -> Response {
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
        .into_response()
}

/// Bind the preferred port, or the next free one, or any free port.
pub async fn bind(preferred: u16) -> io::Result<TcpListener> {
    for p in preferred..preferred.saturating_add(10) {
        if let Ok(l) = TcpListener::bind(("0.0.0.0", p)).await {
            return Ok(l);
        }
    }
    TcpListener::bind(("0.0.0.0", 0)).await
}

pub async fn run(shared: Arc<Shared>, backends: Backends, preferred_port: u16) -> io::Result<()> {
    let listener = bind(preferred_port).await?;
    serve(listener, shared, backends).await
}

pub async fn serve(
    listener: TcpListener,
    shared: Arc<Shared>,
    backends: Backends,
) -> io::Result<()> {
    shared
        .port
        .store(listener.local_addr()?.port(), Ordering::Relaxed);
    let ctx = Arc::new(ServerCtx {
        shared,
        backends,
        stats: stats::spawn_sampler(),
    });
    let app = Router::new()
        .route(
            "/",
            get(|| async { asset("text/html; charset=utf-8", INDEX_HTML) }),
        )
        .route(
            "/controller.js",
            get(|| async { asset("text/javascript; charset=utf-8", CONTROLLER_JS) }),
        )
        .route(
            "/controller.css",
            get(|| async { asset("text/css; charset=utf-8", CONTROLLER_CSS) }),
        )
        .route(
            "/vendor/jsQR.js",
            get(|| async { asset("text/javascript; charset=utf-8", JSQR_JS) }),
        )
        .route("/health", get(|| async { "ok" }))
        .route(
            "/favicon.ico",
            get(|| async { axum::http::StatusCode::NO_CONTENT }),
        )
        .route("/ws", get(ws_handler))
        .with_state(ctx);
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    State(ctx): State<Arc<ServerCtx>>,
) -> Response {
    ws.max_message_size(64 * 1024)
        .on_upgrade(move |socket| handle_socket(socket, ctx, addr.ip()))
}

fn text(v: serde_json::Value) -> Message {
    Message::Text(v.to_string().into())
}

async fn next_text(stream: &mut SplitStream<WebSocket>) -> Option<String> {
    while let Some(Ok(m)) = stream.next().await {
        match m {
            Message::Text(t) => return Some(t.as_str().to_owned()),
            Message::Close(_) => return None,
            _ => {}
        }
    }
    None
}

async fn reject(sink: &mut SplitSink<WebSocket, Message>, code: &str) {
    let _ = sink.send(text(json!({"t": "error", "code": code}))).await;
    let _ = sink.send(Message::Close(None)).await;
}

fn clean_name(name: Option<String>) -> String {
    let n: String = name
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(40)
        .collect();
    if n.trim().is_empty() {
        "Phone".to_string()
    } else {
        n.trim().to_string()
    }
}

struct ClientGuard {
    shared: Arc<Shared>,
    id: u64,
}

impl Drop for ClientGuard {
    fn drop(&mut self) {
        if let Ok(mut m) = self.shared.clients.lock() {
            m.remove(&self.id);
        }
    }
}

struct Conn {
    view: Arc<Mutex<ViewSettings>>,
    rect: Arc<Mutex<Option<Rect>>>,
    denied_sent: bool,
}

async fn handle_socket(socket: WebSocket, ctx: Arc<ServerCtx>, ip: IpAddr) {
    let (mut sink, mut stream) = socket.split();

    // ---- authenticate ----
    let first = tokio::time::timeout(Duration::from_secs(8), next_text(&mut stream))
        .await
        .ok()
        .flatten();
    let Some(ClientMsg::Auth { pin, token, name }) =
        first.and_then(|t| serde_json::from_str::<ClientMsg>(&t).ok())
    else {
        reject(&mut sink, "auth").await;
        return;
    };
    let allowed = ctx
        .shared
        .limiter
        .lock()
        .map(|mut l| l.allowed(ip, Instant::now()))
        .unwrap_or(false);
    if !allowed {
        reject(&mut sink, "rate_limited").await;
        return;
    }
    let ok = ctx
        .shared
        .credentials()
        .check(pin.as_deref(), token.as_deref());
    if let Ok(mut l) = ctx.shared.limiter.lock() {
        if ok {
            l.ok(ip);
        } else {
            l.fail(ip, Instant::now());
        }
    }
    if !ok {
        reject(&mut sink, "auth").await;
        return;
    }

    // ---- register + hello ----
    let id = ctx.shared.next_id.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut m) = ctx.shared.clients.lock() {
        m.insert(
            id,
            ClientInfo {
                id,
                name: clean_name(name),
                ip: ip.to_string(),
                since: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0),
            },
        );
    }
    let _guard = ClientGuard {
        shared: ctx.shared.clone(),
        id,
    };

    let factory: ScreenFactory = ctx.backends.screen.clone();
    let monitors = tokio::task::spawn_blocking(move || (factory)().monitors())
        .await
        .unwrap_or_default();
    let hello = text(json!({
        "t": "hello",
        "v": 1,
        "host": ctx.shared.host_name,
        "monitors": monitors,
        "control": ctx.shared.allow_control.load(Ordering::Relaxed),
        "view": ctx.shared.allow_view.load(Ordering::Relaxed),
    }));
    if sink.send(hello).await.is_err() {
        return;
    }

    // ---- writer + capture thread ----
    let (tx, mut rx) = mpsc::channel::<Message>(8);
    let writer = tokio::spawn(async move {
        while let Some(m) = rx.recv().await {
            if sink.send(m).await.is_err() {
                break;
            }
        }
        let _ = sink.close().await;
    });

    let alive = Arc::new(AtomicBool::new(true));
    let mut conn = Conn {
        view: Arc::new(Mutex::new(ViewSettings::default())),
        rect: Arc::new(Mutex::new(None)),
        denied_sent: false,
    };
    {
        let (shared, factory, view, rect, tx, alive) = (
            ctx.shared.clone(),
            ctx.backends.screen.clone(),
            conn.view.clone(),
            conn.rect.clone(),
            tx.clone(),
            alive.clone(),
        );
        let _ = std::thread::Builder::new()
            .name("capture".into())
            .spawn(move || capture_loop(shared, factory, view, rect, tx, alive));
    }

    // ---- main loop ----
    let mut kick = ctx.shared.subscribe_kick();
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            m = stream.next() => match m {
                Some(Ok(Message::Text(t))) => {
                    if let Ok(msg) = serde_json::from_str::<ClientMsg>(t.as_str()) {
                        handle_msg(&ctx, &mut conn, msg, &tx).await;
                    }
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                _ => {}
            },
            _ = kick.changed() => {
                let _ = tx.send(text(json!({"t": "error", "code": "reset"}))).await;
                break;
            }
            _ = tick.tick() => {
                let snap = ctx.stats.read().map(|s| serde_json::to_string(&*s).ok()).ok().flatten();
                if let Some(s) = snap {
                    let _ = tx.try_send(Message::Text(s.into()));
                }
            }
        }
    }

    alive.store(false, Ordering::Relaxed);
    drop(tx);
    let _ = tokio::time::timeout(Duration::from_secs(2), writer).await;
}

async fn handle_msg(
    ctx: &Arc<ServerCtx>,
    conn: &mut Conn,
    msg: ClientMsg,
    tx: &mpsc::Sender<Message>,
) {
    let control = ctx.shared.allow_control.load(Ordering::Relaxed);
    match msg {
        ClientMsg::Auth { .. } => {}
        ClientMsg::Ping { ts } => {
            let _ = tx.send(text(json!({"t": "pong", "ts": ts}))).await;
        }
        ClientMsg::View {
            on,
            q,
            w,
            fps,
            monitor,
        } => {
            if on && !ctx.shared.allow_view.load(Ordering::Relaxed) {
                let _ = tx.send(text(json!({"t": "denied", "what": "view"}))).await;
                return;
            }
            if let Ok(mut v) = conn.view.lock() {
                v.apply(on, q, w, fps, monitor);
            }
        }
        ClientMsg::Power { a } => {
            if !control {
                let _ = tx
                    .send(text(json!({"t": "denied", "what": "control"})))
                    .await;
                return;
            }
            let sys = ctx.backends.system.clone();
            let res = tokio::task::spawn_blocking(move || sys.power(a))
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
            let _ = tx
                .send(text(
                    json!({"t": "power_result", "ok": res.is_ok(), "err": res.err()}),
                ))
                .await;
        }
        other => {
            if !control {
                if !conn.denied_sent {
                    conn.denied_sent = true;
                    let _ = tx
                        .send(text(json!({"t": "denied", "what": "control"})))
                        .await;
                }
                return;
            }
            let rect = conn.rect.lock().ok().and_then(|r| *r);
            if let Some(cmd) = to_input(&other, rect) {
                ctx.backends.input.send(cmd);
            }
        }
    }
}

/// Runs on its own thread: grabs, de-duplicates, encodes and queues frames while viewing is on.
fn capture_loop(
    shared: Arc<Shared>,
    factory: ScreenFactory,
    view: Arc<Mutex<ViewSettings>>,
    rect: Arc<Mutex<Option<Rect>>>,
    tx: mpsc::Sender<Message>,
    alive: Arc<AtomicBool>,
) {
    let mut src = factory();
    let mut last_hash: u64 = 0;
    let mut last_cursor = (f32::NAN, f32::NAN);

    while alive.load(Ordering::Relaxed) {
        let vs = view.lock().map(|v| *v).unwrap_or_default();
        if !vs.on || !shared.allow_view.load(Ordering::Relaxed) {
            last_hash = 0;
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        let started = Instant::now();
        if tx.capacity() == 0 {
            // Client is behind: skip this frame entirely instead of queueing stale ones.
            std::thread::sleep(Duration::from_millis(30));
            continue;
        }
        match src.grab(vs.monitor) {
            Some(frame) => {
                if let Ok(mut r) = rect.lock() {
                    *r = Some(Rect {
                        x: frame.x,
                        y: frame.y,
                        w: frame.w,
                        h: frame.h,
                    });
                }
                let settings_mix =
                    ((vs.w as u64) << 32) ^ ((vs.q as u64) << 8) ^ ((vs.monitor as u64) << 48);
                let h = encode::fast_hash(&frame.rgba) ^ settings_mix;
                if h != last_hash {
                    if let Some(jpeg) = encode::encode_jpeg(&frame, vs.w, vs.q) {
                        match tx.try_send(Message::Binary(jpeg.into())) {
                            Ok(()) => last_hash = h,
                            Err(TrySendError::Full(_)) => {}
                            Err(TrySendError::Closed(_)) => break,
                        }
                    }
                }
                if let Some((cx, cy)) = src.cursor() {
                    let fx = (cx - frame.x) as f32 / frame.w.max(1) as f32;
                    let fy = (cy - frame.y) as f32 / frame.h.max(1) as f32;
                    if (fx - last_cursor.0).abs() > 0.0005
                        || (fy - last_cursor.1).abs() > 0.0005
                        || last_cursor.0.is_nan()
                    {
                        last_cursor = (fx, fy);
                        let _ = tx.try_send(text(json!({"t": "cursor", "x": fx, "y": fy})));
                    }
                }
            }
            None => std::thread::sleep(Duration::from_millis(200)),
        }
        let frame_time = Duration::from_millis(1000 / vs.fps.max(1) as u64);
        if let Some(rest) = frame_time.checked_sub(started.elapsed()) {
            std::thread::sleep(rest);
        }
    }
}
