//! Faza 43: the server's resources for the administrator's panel.
//!
//! One loop samples the machine:
//! - CPU (total, per core, Lisek's own process), memory and swap, network;
//! - the GPUs, the transcodes, the container's limits;
//! - the samples go into a ring buffer (`RING` samples).
//!
//! It samples every `FAST` while somebody looks at the panel (a request in
//! the last `VIEWING`), otherwise every `SLOW`: an idle server pays almost
//! nothing. No request reads the database or runs a tool: they copy the
//! buffer.
//!
//! GPUs, all optional and never an error when missing:
//! - NVIDIA: `nvidia-smi` (CSV, `TOOL_TIMEOUT`), every `GPU_EVERY`;
//! - AMD: sysfs (`gpu_busy_percent`, VRAM, temperature);
//! - Intel: the card is listed; its load needs `intel_gpu_top` (root), so it
//!   stays unknown.
//!
//! In a container, the cgroup limits (CPU quota, memory limit) are read
//! too: the host may have 64 GB while the container may use 4.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde::Serialize;

pub const FAST: Duration = Duration::from_secs(2);
pub const SLOW: Duration = Duration::from_secs(60);
pub const VIEWING: Duration = Duration::from_secs(30);
/// 15 minutes of fast samples.
pub const RING: usize = 450;
const GPU_EVERY: Duration = Duration::from_secs(5);
const TOOL_TIMEOUT: Duration = Duration::from_secs(2);
/// After `nvidia-smi` is missing or fails, try again this much later.
const TOOL_RETRY: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, Default, Serialize, utoipa::ToSchema)]
#[schema(as = ResourceSample)]
pub struct Sample {
    pub at: DateTime<Utc>,
    /// Whole machine, percent.
    pub cpu: f32,
    /// Per logical core, percent.
    pub cores: Vec<f32>,
    /// Lisek's own process: percent of one core (may exceed 100), bytes.
    pub process_cpu: f32,
    pub process_memory: u64,
    pub memory_used: u64,
    pub memory_available: u64,
    pub swap_used: u64,
    /// Bytes per second over every interface.
    pub net_rx: u64,
    pub net_tx: u64,
    pub load: Option<[f64; 3]>,
    pub gpus: Vec<GpuSample>,
    /// FFmpeg transcodes now (hardware / software).
    pub transcodes_hardware: i64,
    pub transcodes_software: i64,
    /// The container's memory in use (cgroup), when limited.
    pub cgroup_memory: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, utoipa::ToSchema)]
pub struct GpuSample {
    pub index: u32,
    pub vendor: String,
    pub name: String,
    pub utilization: Option<f32>,
    pub encoder: Option<f32>,
    pub decoder: Option<f32>,
    pub memory_used: Option<u64>,
    pub memory_total: Option<u64>,
    pub temperature: Option<f32>,
    pub power_watts: Option<f32>,
}

#[derive(Debug, Clone, Default, Serialize, utoipa::ToSchema)]
pub struct Machine {
    pub cpu_brand: String,
    pub logical_cores: usize,
    pub physical_cores: Option<usize>,
    /// CPU sockets (Linux `/proc/cpuinfo`), when known.
    pub sockets: Option<usize>,
    pub frequency_mhz: Option<u64>,
    pub memory_total: u64,
    pub swap_total: u64,
    pub os: String,
    pub kernel: Option<String>,
    pub arch: String,
    pub host_name: Option<String>,
    pub uptime_seconds: Option<u64>,
    pub temperatures: Vec<Temperature>,
    pub cgroup: Option<CgroupLimits>,
    /// Why there are no GPU numbers (`no_gpu`, `nvidia_smi_missing`, ...).
    pub gpu_note: Option<String>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct Temperature {
    pub label: String,
    pub celsius: f32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, utoipa::ToSchema)]
pub struct CgroupLimits {
    /// CPU quota in cores (`cpu.max`: 150000/100000 = 1.5).
    pub cpus: Option<f64>,
    pub memory_limit: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, utoipa::ToSchema)]
pub struct Resources {
    pub machine: Machine,
    /// Oldest first; only those after `since` when asked.
    pub samples: Vec<Sample>,
    /// Seconds between samples now.
    pub interval_seconds: u64,
}

#[derive(Default)]
struct Store {
    machine: Machine,
    samples: VecDeque<Sample>,
    viewed: Option<Instant>,
}

static STORE: LazyLock<Mutex<Store>> = LazyLock::new(Default::default);
static WAKE: LazyLock<tokio::sync::Notify> = LazyLock::new(tokio::sync::Notify::new);

/// For the panel: marks that somebody looks (fast sampling) and copies the buffer.
pub fn snapshot(since: Option<DateTime<Utc>>) -> Resources {
    let Ok(mut store) = STORE.lock() else { return Resources::default() };
    let was_idle = store.viewed.is_none_or(|v| v.elapsed() > VIEWING);
    store.viewed = Some(Instant::now());
    if was_idle {
        WAKE.notify_one();
    }
    let samples = store.samples.iter().filter(|s| since.is_none_or(|t| s.at > t)).cloned().collect();
    Resources { machine: store.machine.clone(), samples, interval_seconds: if was_idle { SLOW.as_secs() } else { FAST.as_secs() } }
}

/// The machine's facts without marking the panel as watched (the server tile).
pub fn snapshot_machine() -> Machine {
    let mut machine = STORE.lock().map(|s| s.machine.clone()).unwrap_or_default();
    if machine.os.is_empty() {
        machine.os = std::env::consts::OS.into();
        machine.arch = std::env::consts::ARCH.into();
    }
    machine
}

fn viewing() -> bool {
    STORE.lock().map(|s| s.viewed.is_some_and(|v| v.elapsed() < VIEWING)).unwrap_or(false)
}

/// The loop (spawned once from `main`).
pub async fn run(transcodes: impl Fn() -> (i64, i64) + Send + 'static) {
    use sysinfo::{CpuRefreshKind, MemoryRefreshKind, Networks, ProcessesToUpdate, RefreshKind, System};
    let Ok(mut system) = System::new_with_specifics(
        RefreshKind::nothing().with_cpu(CpuRefreshKind::everything()).with_memory(MemoryRefreshKind::everything()),
    ) else {
        tracing::info!("system resources are not readable on this platform; the panel shows none");
        return;
    };
    let mut networks = Networks::new_with_refreshed_list().ok();
    let pid = sysinfo::get_current_pid().ok();
    let machine = machine_info(&system);
    if let Ok(mut store) = STORE.lock() {
        store.machine = machine;
    }
    let mut gpu = GpuReader::default();
    let mut last = Instant::now();
    loop {
        let fast = viewing();
        tokio::select! {
            () = tokio::time::sleep(if fast { FAST } else { SLOW }) => {}
            () = WAKE.notified() => {}
        }
        system.refresh_cpu_usage();
        system.refresh_memory();
        if let Some(pid) = pid {
            system.refresh_processes(ProcessesToUpdate::Some(&[pid]), false);
        }
        let elapsed = last.elapsed().as_secs_f64().max(0.001);
        last = Instant::now();
        let (rx, tx) = match networks.as_mut() {
            Some(n) => {
                n.refresh(true);
                n.values().fold((0u64, 0u64), |(r, t), d| (r + d.received(), t + d.transmitted()))
            }
            None => (0, 0),
        };
        let process = pid.and_then(|p| system.process(p));
        let gpus = gpu.read(fast).await;
        let (hardware, software) = transcodes();
        let sample = Sample {
            at: Utc::now(),
            cpu: system.global_cpu_usage(),
            cores: system.cpus().iter().map(|c| c.usage()).collect(),
            process_cpu: process.map(|p| p.cpu_usage()).unwrap_or(0.0),
            process_memory: process.map(|p| p.memory()).unwrap_or(0),
            memory_used: system.used_memory(),
            memory_available: system.available_memory(),
            swap_used: system.used_swap(),
            net_rx: (rx as f64 / elapsed) as u64,
            net_tx: (tx as f64 / elapsed) as u64,
            load: System::load_average().ok().map(|l| [l.one, l.five, l.fifteen]),
            gpus,
            transcodes_hardware: hardware,
            transcodes_software: software,
            cgroup_memory: cgroup_memory_current(Path::new("/sys/fs/cgroup")),
        };
        if let Ok(mut store) = STORE.lock() {
            store.machine.gpu_note = gpu.note.clone();
            store.samples.push_back(sample);
            while store.samples.len() > RING {
                store.samples.pop_front();
            }
        }
    }
}

fn machine_info(system: &sysinfo::System) -> Machine {
    use sysinfo::{Components, System};
    let cpus = system.cpus();
    let temperatures = Components::new_with_refreshed_list()
        .map(|c| c.iter().filter_map(|x| x.temperature().map(|t| Temperature { label: x.label().chars().take(60).collect(), celsius: t })).take(16).collect())
        .unwrap_or_default();
    Machine {
        cpu_brand: cpus.first().map(|c| c.brand().trim().to_owned()).filter(|b| !b.is_empty()).unwrap_or_else(|| "?".into()),
        logical_cores: cpus.len(),
        physical_cores: System::physical_core_count().ok(),
        sockets: std::fs::read_to_string("/proc/cpuinfo").ok().and_then(|t| sockets_of(&t)),
        frequency_mhz: cpus.first().map(|c| c.frequency()).filter(|f| *f > 0),
        memory_total: system.total_memory(),
        swap_total: system.total_swap(),
        os: System::long_os_version().or_else(|_| System::name()).unwrap_or_else(|_| std::env::consts::OS.into()),
        kernel: System::kernel_version().ok(),
        arch: System::cpu_arch(),
        host_name: System::host_name().ok(),
        uptime_seconds: System::uptime().ok(),
        temperatures,
        cgroup: cgroup_limits(Path::new("/sys/fs/cgroup")),
        gpu_note: None,
    }
}

/// Distinct `physical id` lines of `/proc/cpuinfo` (sockets); `None` when absent.
pub fn sockets_of(cpuinfo: &str) -> Option<usize> {
    let mut ids: Vec<&str> = cpuinfo
        .lines()
        .filter_map(|l| l.split_once(':').filter(|(k, _)| k.trim() == "physical id").map(|(_, v)| v.trim()))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    (!ids.is_empty()).then_some(ids.len())
}

// --- Containers -------------------------------------------------------------------------------

/// cgroup v2 (`cpu.max`, `memory.max`) or v1 (`cpu/cpu.cfs_quota_us`,
/// `memory/memory.limit_in_bytes`). `None` when nothing is limited.
pub fn cgroup_limits(root: &Path) -> Option<CgroupLimits> {
    let read = |p: &str| std::fs::read_to_string(root.join(p)).ok();
    let cpus = read("cpu.max").and_then(|t| parse_cpu_max(&t)).or_else(|| {
        let quota: i64 = read("cpu/cpu.cfs_quota_us")?.trim().parse().ok()?;
        let period: i64 = read("cpu/cpu.cfs_period_us")?.trim().parse().ok()?;
        (quota > 0 && period > 0).then_some(quota as f64 / period as f64)
    });
    let memory_limit = read("memory.max").and_then(|t| parse_memory_max(&t)).or_else(|| read("memory/memory.limit_in_bytes").and_then(|t| parse_memory_max(&t)));
    (cpus.is_some() || memory_limit.is_some()).then_some(CgroupLimits { cpus, memory_limit })
}

fn cgroup_memory_current(root: &Path) -> Option<u64> {
    std::fs::read_to_string(root.join("memory.current"))
        .or_else(|_| std::fs::read_to_string(root.join("memory/memory.usage_in_bytes")))
        .ok()
        .and_then(|t| t.trim().parse().ok())
}

/// `150000 100000` is 1.5 cores; `max 100000` is no limit.
pub fn parse_cpu_max(text: &str) -> Option<f64> {
    let mut parts = text.split_whitespace();
    let quota: f64 = parts.next()?.parse().ok()?;
    let period: f64 = parts.next().unwrap_or("100000").parse().ok()?;
    (period > 0.0).then_some(quota / period)
}

/// `max` and values near `u64::MAX` (v1 "no limit") are no limit.
pub fn parse_memory_max(text: &str) -> Option<u64> {
    let value: u64 = text.trim().parse().ok()?;
    (value < (1 << 60)).then_some(value)
}

// --- GPUs ----------------------------------------------------------------------------------------

#[derive(Default)]
struct GpuReader {
    last: Option<Instant>,
    cached: Vec<GpuSample>,
    nvidia_off_until: Option<Instant>,
    note: Option<String>,
}

impl GpuReader {
    async fn read(&mut self, fast: bool) -> Vec<GpuSample> {
        if self.last.is_some_and(|l| l.elapsed() < if fast { GPU_EVERY } else { SLOW }) {
            return self.cached.clone();
        }
        self.last = Some(Instant::now());
        let mut gpus = Vec::new();
        if self.nvidia_off_until.is_none_or(|t| Instant::now() > t) {
            match nvidia_smi().await {
                Ok(text) => gpus.extend(parse_nvidia_smi(&text)),
                Err(_) => self.nvidia_off_until = Some(Instant::now() + TOOL_RETRY),
            }
        }
        let sysfs = tokio::task::spawn_blocking(|| read_drm(Path::new("/sys/class/drm"))).await.unwrap_or_default();
        for g in sysfs {
            // NVIDIA cards are listed by nvidia-smi already.
            if !(g.vendor == "nvidia" && gpus.iter().any(|x| x.vendor == "nvidia")) {
                gpus.push(g);
            }
        }
        for (i, g) in gpus.iter_mut().enumerate() {
            g.index = i as u32;
        }
        self.note = if gpus.is_empty() {
            Some(if Path::new("/.dockerenv").exists() { "gpu_not_visible_in_container".into() } else { "no_gpu".into() })
        } else {
            None
        };
        self.cached = gpus.clone();
        gpus
    }
}

async fn nvidia_smi() -> Result<String, ()> {
    let run = tokio::process::Command::new("nvidia-smi")
        .args([
            "--query-gpu=index,name,utilization.gpu,utilization.encoder,utilization.decoder,memory.used,memory.total,temperature.gpu,power.draw",
            "--format=csv,noheader,nounits",
        ])
        .kill_on_drop(true)
        .output();
    match tokio::time::timeout(TOOL_TIMEOUT, run).await {
        Ok(Ok(out)) if out.status.success() => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
        _ => Err(()),
    }
}

/// `nvidia-smi --format=csv,noheader,nounits` lines; `[N/A]` and
/// `[Not Supported]` become unknown.
pub fn parse_nvidia_smi(text: &str) -> Vec<GpuSample> {
    let number = |s: &str| s.trim().parse::<f32>().ok();
    text.lines()
        .filter_map(|line| {
            let cols: Vec<&str> = line.split(',').map(str::trim).collect();
            if cols.len() < 9 || cols[1].is_empty() {
                return None;
            }
            Some(GpuSample {
                index: cols[0].parse().unwrap_or(0),
                vendor: "nvidia".into(),
                name: cols[1].chars().take(80).collect(),
                utilization: number(cols[2]),
                encoder: number(cols[3]),
                decoder: number(cols[4]),
                memory_used: number(cols[5]).map(|m| (m as u64) * 1024 * 1024),
                memory_total: number(cols[6]).map(|m| (m as u64) * 1024 * 1024),
                temperature: number(cols[7]),
                power_watts: number(cols[8]),
            })
        })
        .collect()
}

/// Cards under `/sys/class/drm/cardN/device`: vendor by PCI id; AMD load,
/// VRAM and temperature from its files.
pub fn read_drm(root: &Path) -> Vec<GpuSample> {
    let Ok(entries) = std::fs::read_dir(root) else { return Vec::new() };
    let mut cards: Vec<_> = entries
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.starts_with("card") && name[4..].chars().all(|c| c.is_ascii_digit()) && name.len() > 4
        })
        .map(|e| e.path())
        .collect();
    cards.sort();
    let mut out = Vec::new();
    for card in cards {
        let device = card.join("device");
        let read = |f: &str| std::fs::read_to_string(device.join(f)).ok().map(|s| s.trim().to_owned());
        let vendor = match read("vendor").as_deref() {
            Some("0x10de") => "nvidia",
            Some("0x1002") => "amd",
            Some("0x8086") => "intel",
            _ => continue,
        };
        let temperature = std::fs::read_dir(device.join("hwmon"))
            .ok()
            .and_then(|mut d| d.next())
            .and_then(|e| e.ok())
            .and_then(|e| std::fs::read_to_string(e.path().join("temp1_input")).ok())
            .and_then(|t| t.trim().parse::<f32>().ok())
            .map(|milli| milli / 1000.0);
        let name = read("product_name").or_else(|| read("device").map(|d| format!("{} {d}", vendor.to_uppercase()))).unwrap_or_else(|| vendor.to_uppercase());
        out.push(GpuSample {
            index: 0,
            vendor: vendor.into(),
            name,
            utilization: read("gpu_busy_percent").and_then(|v| v.parse().ok()),
            encoder: None,
            decoder: None,
            memory_used: read("mem_info_vram_used").and_then(|v| v.parse().ok()),
            memory_total: read("mem_info_vram_total").and_then(|v| v.parse().ok()),
            temperature,
            power_watts: None,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvidia_smi_lines() {
        let two = "0, NVIDIA GeForce RTX 3060, 12, 35, 4, 1500, 12288, 54, 38.12\n1, Tesla T4, [N/A], [Not Supported], 0, 0, 15360, 40, [N/A]\n";
        let gpus = parse_nvidia_smi(two);
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[0].name, "NVIDIA GeForce RTX 3060");
        assert_eq!((gpus[0].utilization, gpus[0].encoder, gpus[0].temperature), (Some(12.0), Some(35.0), Some(54.0)));
        assert_eq!(gpus[0].memory_total, Some(12288 * 1024 * 1024));
        assert_eq!((gpus[1].utilization, gpus[1].encoder, gpus[1].power_watts), (None, None, None));
        assert!(parse_nvidia_smi("").is_empty());
        assert!(parse_nvidia_smi("NVIDIA-SMI has failed because it couldn't communicate with the NVIDIA driver.").is_empty());
    }

    #[test]
    fn drm_cards_from_sysfs() {
        let root = tempfile::tempdir().unwrap();
        let card = |n: &str, vendor: &str, files: &[(&str, &str)]| {
            let dir = root.path().join(n).join("device");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("vendor"), vendor).unwrap();
            for (f, v) in files {
                std::fs::write(dir.join(f), v).unwrap();
            }
        };
        card("card0", "0x8086\n", &[("device", "0x46a6")]);
        card("card1", "0x1002\n", &[("gpu_busy_percent", "37\n"), ("mem_info_vram_used", "1073741824"), ("mem_info_vram_total", "8589934592"), ("product_name", "Radeon RX 6600")]);
        std::fs::create_dir_all(root.path().join("card1/device/hwmon/hwmon3")).unwrap();
        std::fs::write(root.path().join("card1/device/hwmon/hwmon3/temp1_input"), "61000").unwrap();
        // Connectors (card1-HDMI-A-1) and unknown vendors are not cards.
        std::fs::create_dir_all(root.path().join("card1-HDMI-A-1")).unwrap();
        card("card2", "0x1234", &[]);
        let gpus = read_drm(root.path());
        assert_eq!(gpus.len(), 2);
        assert_eq!((gpus[0].vendor.as_str(), gpus[0].utilization), ("intel", None));
        assert_eq!((gpus[1].name.as_str(), gpus[1].utilization, gpus[1].temperature), ("Radeon RX 6600", Some(37.0), Some(61.0)));
        assert_eq!(gpus[1].memory_total, Some(8_589_934_592));
        assert!(read_drm(Path::new("/nonexistent/drm")).is_empty(), "no sysfs: no GPUs, no panic");
    }

    #[test]
    fn cgroup_limits_v1_and_v2() {
        assert_eq!(parse_cpu_max("150000 100000\n"), Some(1.5));
        assert_eq!(parse_cpu_max("max 100000"), None);
        assert_eq!(parse_memory_max("4294967296\n"), Some(4_294_967_296));
        assert_eq!(parse_memory_max("max"), None);
        assert_eq!(parse_memory_max("9223372036854771712"), None, "v1 without a limit");
        let v2 = tempfile::tempdir().unwrap();
        std::fs::write(v2.path().join("cpu.max"), "200000 100000").unwrap();
        std::fs::write(v2.path().join("memory.max"), "4294967296").unwrap();
        assert_eq!(cgroup_limits(v2.path()), Some(CgroupLimits { cpus: Some(2.0), memory_limit: Some(4_294_967_296) }));
        let v1 = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(v1.path().join("cpu")).unwrap();
        std::fs::create_dir_all(v1.path().join("memory")).unwrap();
        std::fs::write(v1.path().join("cpu/cpu.cfs_quota_us"), "-1").unwrap();
        std::fs::write(v1.path().join("cpu/cpu.cfs_period_us"), "100000").unwrap();
        std::fs::write(v1.path().join("memory/memory.limit_in_bytes"), "9223372036854771712").unwrap();
        assert_eq!(cgroup_limits(v1.path()), None, "nothing limited");
        assert_eq!(cgroup_limits(Path::new("/nonexistent")), None);
    }

    #[test]
    fn sockets_from_cpuinfo() {
        let two = "processor\t: 0\nphysical id\t: 0\n\nprocessor\t: 1\nphysical id\t: 1\n\nprocessor\t: 2\nphysical id\t: 0\n";
        assert_eq!(sockets_of(two), Some(2));
        assert_eq!(sockets_of("processor : 0\nmodel name : ARM\n"), None);
    }

    #[test]
    fn the_snapshot_is_a_copy_and_marks_viewing() {
        if let Ok(mut store) = STORE.lock() {
            store.samples.clear();
            for i in 0..(RING + 10) {
                store.samples.push_back(Sample { at: Utc::now() + chrono::Duration::seconds(i as i64), ..Default::default() });
                while store.samples.len() > RING {
                    store.samples.pop_front();
                }
            }
        }
        let all = snapshot(None);
        assert_eq!(all.samples.len(), RING);
        assert!(viewing());
        let since = all.samples[RING - 3].at;
        assert_eq!(snapshot(Some(since)).samples.len(), 2, "only newer samples");
    }
}
