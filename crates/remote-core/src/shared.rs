//! State shared between the Tauri UI layer and the network server.

use crate::auth::{Credentials, RateLimiter};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::Duration;
use tokio::sync::watch;

#[derive(Clone, Debug, Serialize)]
pub struct ClientInfo {
    pub id: u64,
    pub name: String,
    pub ip: String,
    /// Unix seconds when the device connected.
    pub since: u64,
}

pub struct Shared {
    pub creds: RwLock<Credentials>,
    pub allow_control: AtomicBool,
    pub allow_view: AtomicBool,
    pub clients: Mutex<HashMap<u64, ClientInfo>>,
    pub next_id: AtomicU64,
    pub limiter: Mutex<RateLimiter>,
    pub port: AtomicU16,
    pub host_name: String,
    kick_tx: watch::Sender<u64>,
}

impl Shared {
    pub fn new(creds: Credentials, host_name: String) -> Self {
        let (kick_tx, _) = watch::channel(0u64);
        Self {
            creds: RwLock::new(creds),
            allow_control: AtomicBool::new(true),
            allow_view: AtomicBool::new(true),
            clients: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            limiter: Mutex::new(RateLimiter::new(5, Duration::from_secs(60))),
            port: AtomicU16::new(0),
            host_name,
            kick_tx,
        }
    }

    pub fn port(&self) -> u16 {
        self.port.load(Ordering::Relaxed)
    }

    pub fn credentials(&self) -> Credentials {
        self.creds
            .read()
            .map(|c| c.clone())
            .unwrap_or_else(|p| p.into_inner().clone())
    }

    /// Replace PIN and token and disconnect every device.
    pub fn reset_credentials(&self) -> Credentials {
        let fresh = Credentials::generate();
        match self.creds.write() {
            Ok(mut c) => *c = fresh.clone(),
            Err(p) => *p.into_inner() = fresh.clone(),
        }
        self.kick_all();
        fresh
    }

    pub fn kick_all(&self) {
        self.kick_tx.send_modify(|v| *v += 1);
    }

    pub fn subscribe_kick(&self) -> watch::Receiver<u64> {
        self.kick_tx.subscribe()
    }

    pub fn client_list(&self) -> Vec<ClientInfo> {
        let mut v: Vec<ClientInfo> = self
            .clients
            .lock()
            .map(|m| m.values().cloned().collect())
            .unwrap_or_default();
        v.sort_by_key(|c| c.id);
        v
    }
}
