//! PC state sampler (CPU, memory, disk, uptime, top processes).

use serde::Serialize;
use std::sync::{Arc, RwLock};
use std::time::Duration;
use sysinfo::{Disks, ProcessesToUpdate, System};

#[derive(Clone, Debug, Default, Serialize)]
pub struct ProcStat {
    pub name: String,
    pub cpu: f32,
    pub mem: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct StatsSnapshot {
    pub t: &'static str,
    pub host: String,
    pub os: String,
    pub cpu: f32,
    pub cores: usize,
    pub mem_used: u64,
    pub mem_total: u64,
    pub disk_used: u64,
    pub disk_total: u64,
    pub uptime: u64,
    pub procs: Vec<ProcStat>,
}

impl Default for StatsSnapshot {
    fn default() -> Self {
        Self {
            t: "stats",
            host: String::new(),
            os: String::new(),
            cpu: 0.0,
            cores: 0,
            mem_used: 0,
            mem_total: 0,
            disk_used: 0,
            disk_total: 0,
            uptime: 0,
            procs: Vec::new(),
        }
    }
}

pub fn host_name() -> String {
    System::host_name().unwrap_or_else(|| "PC".to_string())
}

fn sample_disks() -> (u64, u64) {
    let disks = Disks::new_with_refreshed_list();
    let mut total = 0u64;
    let mut avail = 0u64;
    for d in disks.list().iter().filter(|d| !d.is_removable()) {
        total += d.total_space();
        avail += d.available_space();
    }
    (total.saturating_sub(avail), total)
}

/// Starts a background thread that refreshes the snapshot every second.
pub fn spawn_sampler() -> Arc<RwLock<StatsSnapshot>> {
    let shared = Arc::new(RwLock::new(StatsSnapshot::default()));
    let out = shared.clone();
    std::thread::Builder::new()
        .name("stats-sampler".into())
        .spawn(move || {
            let mut sys = System::new();
            let host = host_name();
            let os =
                System::long_os_version().unwrap_or_else(|| System::name().unwrap_or_default());
            let mut tick: u64 = 0;
            let mut disk = sample_disks();
            let mut procs: Vec<ProcStat> = Vec::new();
            loop {
                sys.refresh_cpu_usage();
                sys.refresh_memory();
                if tick % 2 == 0 {
                    sys.refresh_processes(ProcessesToUpdate::All, true);
                    let mut v: Vec<ProcStat> = sys
                        .processes()
                        .values()
                        .map(|p| ProcStat {
                            name: p.name().to_string_lossy().into_owned(),
                            cpu: p.cpu_usage(),
                            mem: p.memory(),
                        })
                        .collect();
                    v.sort_by(|a, b| {
                        b.cpu
                            .partial_cmp(&a.cpu)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    });
                    v.truncate(5);
                    procs = v;
                }
                if tick % 15 == 0 {
                    disk = sample_disks();
                }
                if let Ok(mut w) = out.write() {
                    *w = StatsSnapshot {
                        t: "stats",
                        host: host.clone(),
                        os: os.clone(),
                        cpu: sys.global_cpu_usage(),
                        cores: sys.cpus().len(),
                        mem_used: sys.used_memory(),
                        mem_total: sys.total_memory(),
                        disk_used: disk.0,
                        disk_total: disk.1,
                        uptime: System::uptime(),
                        procs: procs.clone(),
                    };
                }
                tick += 1;
                std::thread::sleep(Duration::from_secs(1));
            }
        })
        .ok();
    shared
}
