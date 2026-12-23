//! Disk collector for Windows, macOS and Linux (Windows service / launchd daemon /
//! systemd service, because smartctl needs administrator / root rights).
//!
//! It only gathers data: `smartctl -j -x` output per disk, NVMe identify data, live
//! temperature, a 24 h temperature history and daily usage, plus OS details (Windows
//! disk numbers and drive letters; Linux lsblk partitions, hwmon temperatures, btrfs).
//! Parsing and health scoring happen in extension/lib/normalize.js, shared by the
//! desktop app and the GNOME Shell extension.
//!
//! Output: paths::state_file(), {"format": "raw", "disks": [...]}; requests
//! (refresh / self-test) are JSON files dropped into paths::requests_dir().

use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::paths;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const SMART_INTERVAL_TESTING: u64 = 45;
/// smartctl temperature reads of SSD / NVMe without a kernel sensor
const SMART_TEMP_INTERVAL: u64 = if cfg!(target_os = "linux") { 30 } else { 15 };
/// daily power-on hours / bytes written kept for the usage chart
const DAILY_KEEP_DAYS: usize = 31;
/// temperature reads of a disk that is being benchmarked: is it getting too hot?
const BENCH_TEMP_INTERVAL: u64 = 5;
const DISCOVER_INTERVAL: u64 = 60;
const HISTORY_SAMPLE: u64 = 60;
const HISTORY_KEEP: u64 = 24 * 3600;
const STATE_MAX_AGE: u64 = 5;
const WAKE_RETRY: u64 = 6 * 3600;
/// finished tests kept per disk for the trend
const TEST_LOG_KEEP: usize = 20;
/// -d types tried when a disk (usually a USB enclosure) does not answer with the scanned type
const USB_TYPES: &[&str] = &["sat", "sat,12", "usbjmicron", "usbcypress", "usbsunplus", "usbprolific", "sntjmicron", "sntasmedia", "sntrealtek"];
const VIRTUAL_HINTS: &[&str] = &["vmware", "qemu", "vbox", "virtualbox", "virtual disk", "msft virtual", "red hat", "virtio", "bhyve", "xen"];

/// Collector settings (on Linux from /etc/diskguardian/collector.conf).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub struct Config {
    pub smart_interval: u64,
    /// kernel hwmon temperature reads (Linux) / smartctl temperature reads
    pub temp_interval: u64,
    pub hdd_temp_interval: u64,
    /// read HDD temperature through drivetemp (may keep drives from spinning down)
    pub hdd_use_hwmon: bool,
    pub wake_for_first_scan: bool,
    /// Linux: members may send refresh / self-test requests
    pub request_group: String,
    pub ignore: HashSet<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            smart_interval: 300,
            temp_interval: if cfg!(target_os = "linux") { 3 } else { 15 },
            hdd_temp_interval: 60,
            hdd_use_hwmon: false,
            wake_for_first_scan: true,
            request_group: "sudo".into(),
            ignore: HashSet::new(),
        }
    }
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Append a line to the collector log (the service has no console).
pub fn log(msg: &str) {
    let path = paths::log_file();
    if fs::metadata(&path).map(|m| m.len() > 512 * 1024).unwrap_or(false) {
        let _ = fs::remove_file(&path);
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{} {}", now(), msg);
    }
    eprintln!("{msg}");
}

// ------------------------------------------------------------------ smartctl

/// smartctl next to our executable (bundled), then the usual install locations, then PATH.
pub fn find_smartctl() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("SMARTCTL").map(PathBuf::from) {
        if p.is_file() {
            return Some(p);
        }
    }
    let exe_name = if cfg!(windows) { "smartctl.exe" } else { "smartctl" };
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        let p = dir.join(exe_name);
        if p.is_file() {
            return Some(p);
        }
    }
    let known: Vec<&str> = if cfg!(windows) {
        vec![r"C:\Program Files\smartmontools\bin\smartctl.exe", r"C:\Program Files (x86)\smartmontools\bin\smartctl.exe"]
    } else {
        vec!["/opt/homebrew/sbin/smartctl", "/usr/local/sbin/smartctl", "/opt/local/sbin/smartctl", "/usr/sbin/smartctl", "/usr/bin/smartctl"]
    };
    for k in known {
        if Path::new(k).is_file() {
            return Some(PathBuf::from(k));
        }
    }
    std::env::var_os("PATH").and_then(|path| std::env::split_paths(&path).map(|d| d.join(exe_name)).find(|p| p.is_file()))
}

pub fn hide_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

/// Run a command with a timeout; returns (exit code or -1, stdout).
pub(crate) fn run_capture(mut cmd: Command, timeout: Duration) -> (i32, String) {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    hide_window(&mut cmd);
    let Ok(mut child) = cmd.spawn() else { return (-1, String::new()) };
    let Some(mut out) = child.stdout.take() else { return (-1, String::new()) };
    let reader = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = out.read_to_end(&mut buf);
        buf
    });
    let start = Instant::now();
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code().unwrap_or(-1),
            Ok(None) if start.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                break -1;
            }
            Ok(None) => thread::sleep(Duration::from_millis(40)),
            Err(_) => break -1,
        }
    };
    let bytes = reader.join().unwrap_or_default();
    (code, String::from_utf8_lossy(&bytes).into_owned())
}

#[derive(Clone)]
struct Smartctl {
    exe: PathBuf,
}

impl Smartctl {
    fn run(&self, args: &[&str], dev_type: Option<&str>, path: &str, timeout: u64) -> (i32, Value) {
        let mut cmd = Command::new(&self.exe);
        cmd.arg("-j").args(args);
        if let Some(t) = dev_type {
            cmd.arg("-d").arg(t);
        }
        cmd.arg(path);
        let (code, out) = run_capture(cmd, Duration::from_secs(timeout));
        (code, serde_json::from_str(&out).unwrap_or(Value::Null))
    }

    /// NVMe Identify Controller + Identify Namespace 1 (4 KiB each) as hex strings.
    /// smartctl has no option to print them, but its NVMe ioctl debug output
    /// (`-r nvmeioctl,2`) hex-dumps every buffer: " 1f0    00 11 22 ... 16 bytes   ascii".
    /// Lines after the last non-zero one are left out, so the buffers start zeroed.
    fn nvme_identify(&self, path: &str, dev_type: Option<&str>) -> Option<Value> {
        let mut cmd = Command::new(&self.exe);
        cmd.args(["-i", "-r", "nvmeioctl,2"]);
        if let Some(t) = dev_type {
            cmd.arg("-d").arg(t);
        }
        cmd.arg(path);
        let (_, out) = run_capture(cmd, Duration::from_secs(30));
        let mut ctrl: Option<Vec<u8>> = None;
        let mut ns: Option<Vec<u8>> = None;
        // 0 = none, 1 = controller, 2 = namespace
        let mut cur = 0;
        for line in out.lines() {
            let t = line.trim();
            if t.starts_with("[NVMe call:") {
                cur = if !t.contains("opcode=0x06,") {
                    0
                } else if t.contains("cdw10=0x00000001") {
                    ctrl.get_or_insert_with(|| vec![0u8; 4096]);
                    1
                } else if t.contains("cdw10=0x00000000") && t.contains("nsid=0x00000001") {
                    ns.get_or_insert_with(|| vec![0u8; 4096]);
                    2
                } else {
                    0
                };
                continue;
            }
            if cur == 0 || t.starts_with('[') {
                continue;
            }
            let mut it = t.split_whitespace();
            let Some(off) = it.next().and_then(|o| usize::from_str_radix(o, 16).ok()) else { continue };
            let bytes: Vec<u8> = it.take(16).map_while(|b| (b.len() == 2).then(|| u8::from_str_radix(b, 16).ok()).flatten()).collect();
            if bytes.len() != 16 || off + 16 > 4096 {
                continue;
            }
            let buf = if cur == 1 { ctrl.as_mut() } else { ns.as_mut() };
            if let Some(buf) = buf {
                buf[off..off + 16].copy_from_slice(&bytes);
            }
        }
        let hex = |b: &Vec<u8>| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        let ctrl = ctrl.filter(|b| b.iter().any(|&x| x != 0))?;
        Some(json!({"ctrl": hex(&ctrl), "ns": ns.filter(|b| b.iter().any(|&x| x != 0)).as_ref().map(hex)}))
    }

    /// Try `-x`, then `-a`, then `-i -H -A` (USB bridges and VMs often refuse the big logs).
    fn chain(&self, path: &str, dev_type: Option<&str>, wake: bool, tried: &mut Vec<String>) -> (bool, i32, Value) {
        let mut last = (-1, Value::Null);
        let attempts: [(&[&str], u64); 3] = [(&["-x"], 60), (&["-a"], 45), (&["-i", "-H", "-A"], 30)];
        for (args, timeout) in attempts {
            let mut a: Vec<&str> = args.to_vec();
            if !wake {
                a.extend(["-n", "standby"]);
            }
            let (rc, js) = self.run(&a, dev_type, path, timeout);
            let msgs = messages(&js);
            tried.push(format!("smartctl {}{}: {}{}", a.join(" "),
                dev_type.map(|t| format!(" -d {t}")).unwrap_or_default(),
                if rc == -1 && js.is_null() { "timeout / no output".to_string() } else { format!("exit {rc}") },
                if msgs.is_empty() { String::new() } else { format!(" — {}", short(&msgs, 200)) }));
            if is_standby(&msgs) || usable(rc, &js) {
                return (true, rc, js);
            }
            last = (rc, js);
        }
        (false, last.0, last.1)
    }

    /// Returns (rc, json, tried commands, -d type that worked when it had to be probed).
    fn read_smart(&self, path: &str, dev_type: Option<&str>, wake: bool, usb: bool) -> (i32, Value, Vec<String>, Option<String>) {
        let mut tried = Vec::new();
        let (ok, rc, js) = self.chain(path, dev_type, wake, &mut tried);
        if ok {
            return (rc, js, tried, None);
        }
        let maybe_usb = if cfg!(target_os = "linux") {
            usb
        } else {
            usb || dev_type.map(|t| t.starts_with("sat") || t.starts_with("usb") || t.starts_with("scsi")).unwrap_or(true)
        };
        if needs_type(&messages(&js)) || maybe_usb {
            for t in USB_TYPES.iter().copied().filter(|t| Some(*t) != dev_type) {
                let mut a = vec!["-i"];
                if !wake {
                    a.extend(["-n", "standby"]);
                }
                let (prc, pjs) = self.run(&a, Some(t), path, 20);
                let msgs = messages(&pjs);
                tried.push(format!("smartctl {} -d {t}: exit {prc}", a.join(" ")));
                if is_standby(&msgs) {
                    return (prc, pjs, tried, None);
                }
                let ata = pjs.pointer("/device/protocol").and_then(Value::as_str) == Some("ATA");
                if ata && (truthy(pjs.get("model_name")) || truthy(pjs.get("serial_number"))) {
                    let (ok2, rc2, js2) = self.chain(path, Some(t), wake, &mut tried);
                    if ok2 {
                        return (rc2, js2, tried, Some(t.to_string()));
                    }
                }
            }
        }
        (rc, js, tried, None)
    }

    fn scan(&self) -> Vec<(String, Option<String>)> {
        let mut cmd = Command::new(&self.exe);
        cmd.args(["--scan", "-j"]);
        let (_, out) = run_capture(cmd, Duration::from_secs(60));
        let js: Value = serde_json::from_str(&out).unwrap_or(Value::Null);
        js.get("devices")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|d| {
                        let name = d.get("name")?.as_str()?.to_string();
                        let t = d.get("type").and_then(Value::as_str).map(str::to_string);
                        Some((name, t))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// Input of one SMART read on a worker thread.
struct ScanReq {
    path: String,
    dev_type: Option<String>,
    wake: bool,
    usb: bool,
    hdd: bool,
    never_read: bool,
    wake_failed: u64,
    wake_first: bool,
    /// also read NVMe identify data (once per disk)
    identify: bool,
    /// ask a self-encrypting drive for its state (unlock.rs), once per disk; Windows
    /// disk number
    tcg: Option<Option<u32>>,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    btrfs_mounts: Vec<String>,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    knames: HashSet<String>,
    /// Windows disk number (PhysicalDriveN) behind the device, when known
    #[cfg_attr(not(windows), allow(dead_code))]
    win_number: Option<i64>,
    /// smartctl failed on this disk before but the Windows driver answered: ask it first
    #[cfg_attr(not(windows), allow(dead_code))]
    native_first: bool,
}

/// Windows: NVMe health through the storage driver (Intel RST / VMD and other drivers
/// smartctl cannot pass commands through). Returns (smartctl-like json, identify data).
#[cfg(windows)]
fn native_nvme(r: &ScanReq) -> Option<(Value, Option<Value>)> {
    let (js, hex) = crate::windisk::nvme_read(r.win_number?, &r.path)?;
    Some((js, hex.map(|c| json!({"ctrl": c, "ns": null}))))
}

#[cfg(not(windows))]
fn native_nvme(_: &ScanReq) -> Option<(Value, Option<Value>)> {
    None
}

struct ScanResult {
    path: String,
    rc: i32,
    js: Value,
    tried: Vec<String>,
    /// -d type that worked when it had to be probed
    found: Option<String>,
    woke: bool,
    /// Some(..) when identify was attempted
    identify: Option<Option<Value>>,
    /// Some(..) when it was asked
    tcg: Option<Value>,
    btrfs: Option<Value>,
    secs: u64,
    /// the data came from the Windows storage driver, not smartctl
    native: bool,
}

/// The slow part of a SMART read (smartctl calls, each with a timeout). Runs on a worker
/// thread so one slow disk never blocks temperatures, requests or the state file.
/// A sleeping disk is not woken up, except on an explicit refresh or when it has never
/// been read (at most every 6 h while that keeps failing).
fn scan_io(sc: &Smartctl, r: ScanReq) -> ScanResult {
    let started = Instant::now();
    // a disk behind a RAID controller is reached through its logical drive (-d cciss,N)
    let path = crate::raid::smart_dev(r.path.as_str());
    let dt = r.dev_type.as_deref();
    let native_result = |js: Value, id: Option<Value>, tried: Vec<String>| ScanResult {
        path: r.path.clone(), rc: 0, js, tried, found: None, woke: false,
        identify: r.identify.then_some(id), tcg: r.tcg.map(|n| crate::unlock::check(path, n, true)), btrfs: None, secs: started.elapsed().as_secs(), native: true,
    };
    if r.native_first {
        if let Some((js, id)) = native_nvme(&r) {
            return native_result(js, id, vec!["Windows storage driver (NVMe): ok".into()]);
        }
    }
    let (mut rc, mut js, mut tried, mut found) = sc.read_smart(path, dt, r.wake, r.usb);
    let mut woke = r.wake;
    if !r.wake && is_standby(&messages(&js)) && r.never_read && r.wake_first
        && now().saturating_sub(r.wake_failed) > WAKE_RETRY {
        log(&format!("{path} is asleep and has never been read: waking it once"));
        (rc, js, tried, found) = sc.read_smart(path, dt, true, r.usb);
        woke = true;
    }
    // Linux: some USB bridges reject SMART pass-through while the drive is spun down;
    // a small direct read wakes it up, then try again.
    if cfg!(target_os = "linux") && woke && (r.usb || r.hdd) && !usable(rc, &js) && !is_standby(&messages(&js)) {
        log(&format!("{path} did not answer SMART commands: spinning it up with a direct read and retrying"));
        let mut cmd = Command::new("dd");
        cmd.args([&format!("if={path}"), "of=/dev/null", "bs=1M", "count=8", "iflag=direct", "status=none"]);
        let (drc, _) = run_capture(cmd, Duration::from_secs(60));
        thread::sleep(Duration::from_secs(3));
        let (rc2, js2, tried2, found2) = sc.read_smart(path, None, true, r.usb);
        tried.push(format!("spin-up read (dd 8 MiB): exit {drc}"));
        tried.extend(tried2);
        (rc, js, found) = (rc2, js2, found2);
    }
    let ok = usable(rc, &js) && !is_standby(&messages(&js));
    // smartctl got nothing (or a "standby" a RAID / RST driver reports for an NVMe disk
    // it does not pass commands to): ask the Windows storage driver
    if !ok {
        if let Some((njs, id)) = native_nvme(&r) {
            tried.push("Windows storage driver (NVMe): ok".into());
            return native_result(njs, id, tried);
        }
    }
    let nvme = js.pointer("/device/protocol").and_then(Value::as_str) == Some("NVMe");
    let identify = (ok && r.identify && nvme).then(|| sc.nvme_identify(path, found.as_deref().or(dt)));
    // smartctl reached the drive as what it is: a USB case that only guesses is left alone
    let ata = js.pointer("/device/protocol").and_then(Value::as_str) == Some("ATA");
    let tcg = r.tcg.filter(|_| ok && (nvme && !r.usb || ata)).map(|n| crate::unlock::check(path, n, nvme));
    #[cfg(target_os = "linux")]
    let btrfs = ok.then(|| {
        Value::Array(if crate::linux::has_btrfs() {
            r.btrfs_mounts.iter().map(|m| crate::linux::btrfs_info(m, &r.knames)).collect()
        } else {
            Vec::new()
        })
    });
    #[cfg(not(target_os = "linux"))]
    let btrfs = None;
    ScanResult { path: r.path.clone(), rc, js, tried, found, woke, identify, tcg, btrfs, secs: started.elapsed().as_secs(), native: false }
}

fn messages(js: &Value) -> String {
    js.pointer("/smartctl/messages")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|m| m.get("string").and_then(Value::as_str)).collect::<Vec<_>>().join(" | "))
        .unwrap_or_default()
}

fn is_standby(msgs: &str) -> bool {
    let l = msgs.to_lowercase();
    l.contains("is in standby mode") || l.contains("is in sleep mode")
}

fn needs_type(msgs: &str) -> bool {
    let l = msgs.to_lowercase();
    l.contains("unknown usb bridge") || l.contains("specify device type") || l.contains("please specify")
}

/// Python truthiness of a JSON value.
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0).unwrap_or(false),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// The drive waits for the password that is set in it (ATA security): it answers SMART, but
/// every read and write fails.
fn password_locked(js: Option<&Value>) -> bool {
    js.is_some_and(|j| j["ata_security"]["locked"] == true)
}

/// Did smartctl return real data (same rule as the Linux collector)?
fn usable(rc: i32, js: &Value) -> bool {
    if !truthy(js.get("device")) {
        return false;
    }
    const KEYS: [&str; 6] = ["model_name", "serial_number", "smart_status", "ata_smart_attributes",
        "nvme_smart_health_information_log", "scsi_grown_defect_list"];
    if KEYS.iter().any(|k| truthy(js.get(*k))) {
        return true;
    }
    !(rc >= 0 && rc & 2 != 0)
}

fn temp_from(js: &Value) -> Option<i64> {
    let t = js.pointer("/temperature/current").and_then(Value::as_i64)
        .or_else(|| js.pointer("/nvme_smart_health_information_log/temperature").and_then(Value::as_i64))?;
    (t > 0).then_some(t)
}

fn self_test_running(js: &Value) -> bool {
    let ata = js.pointer("/ata_smart_data/self_test/status/value").and_then(Value::as_i64).map(|v| v >> 4 == 15).unwrap_or(false);
    let nvme = js.pointer("/nvme_self_test_log/current_self_test_operation/value").and_then(Value::as_i64).map(|v| v != 0).unwrap_or(false);
    ata || nvme
}

fn short(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// "YYYY-MM-DD" (UTC) of a unix time
fn day_of(ts: u64) -> String {
    let z = (ts / 86400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Power-on hours and bytes written from raw smartctl JSON (same sources as normalize.js).
fn poh_written(js: &Value) -> (Option<u64>, Option<u64>) {
    let poh = js.pointer("/power_on_time/hours").and_then(Value::as_u64)
        .or_else(|| js.pointer("/nvme_smart_health_information_log/power_on_hours").and_then(Value::as_u64));
    let lbs = js.get("logical_block_size").and_then(Value::as_u64).unwrap_or(512);
    let devstat = |name: &str| -> Option<u64> {
        js.pointer("/ata_device_statistics/pages")?.as_array()?.iter()
            .flat_map(|p| p["table"].as_array().into_iter().flatten())
            .find(|r| r["name"] == name && r.pointer("/flags/valid") != Some(&Value::Bool(false)))?
            ["value"].as_u64()
    };
    let attr241 = || -> Option<u64> {
        js.pointer("/ata_smart_attributes/table")?.as_array()?.iter()
            .find(|a| a["id"] == 241)?.pointer("/raw/value")?.as_u64().filter(|v| *v > 0)
    };
    let gb = |v: &Value| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()));
    let written = js.pointer("/nvme_smart_health_information_log/data_units_written").and_then(Value::as_u64).map(|u| u * 512_000)
        .or_else(|| devstat("Logical Sectors Written").map(|s| s * lbs))
        .or_else(|| attr241().map(|s| s * lbs))
        .or_else(|| js.pointer("/scsi_error_counter_log/write/gigabytes_processed").and_then(gb).map(|g| (g * 1e9) as u64));
    (poh, written)
}

// ------------------------------------------------------------------ history

struct History {
    temps: HashMap<String, VecDeque<(u64, i64)>>,
    /// last finished read test per disk key
    read_tests: serde_json::Map<String, Value>,
    /// per disk key: {"poh_daily": {day: hours}, "written_daily": {day: bytes}} (first value of each day)
    daily: serde_json::Map<String, Value>,
    /// per disk key: last finished flash test of each type {"quick": .., "capacity": .., "speed": ..}
    tests: serde_json::Map<String, Value>,
    /// per disk key: summaries of the last finished tests, oldest first (the trend)
    test_log: serde_json::Map<String, Value>,
    /// per disk key, drives without SMART counters: {first_seen, last_seen, connections,
    /// written, read, counted_since} plus the last raw OS counters (w_raw, r_raw)
    usage: serde_json::Map<String, Value>,
    dirty: bool,
}

impl History {
    fn load() -> Self {
        let mut h = History {
            temps: HashMap::new(), read_tests: serde_json::Map::new(), daily: serde_json::Map::new(),
            tests: serde_json::Map::new(), test_log: serde_json::Map::new(), usage: serde_json::Map::new(), dirty: false,
        };
        let Ok(Value::Object(top)) = fs::read_to_string(paths::history_file())
            .map_err(|_| ()).and_then(|t| serde_json::from_str::<Value>(&t).map_err(|_| ()))
        else {
            return h;
        };
        let series = |v: &Value| -> VecDeque<(u64, i64)> {
            v.as_array().map(|a| {
                a.iter().filter_map(|p| Some((p.get(0)?.as_u64()?, p.get(1)?.as_f64()?.round() as i64))).collect()
            }).unwrap_or_default()
        };
        if top.contains_key("temps") || top.contains_key("read_tests") || top.contains_key("daily") {
            for (k, v) in top.get("temps").and_then(Value::as_object).into_iter().flatten() {
                h.temps.insert(k.clone(), series(v));
            }
            if let Some(Value::Object(m)) = top.get("read_tests") {
                h.read_tests = m.clone();
            }
            if let Some(Value::Object(m)) = top.get("daily") {
                h.daily = m.clone();
            }
            for (field, map) in [("tests", &mut h.tests), ("test_log", &mut h.test_log), ("usage", &mut h.usage)] {
                if let Some(Value::Object(m)) = top.get(field) {
                    *map = m.clone();
                }
            }
        } else {
            // history.json of the former Python collector: {key: {temps, poh_daily, written_daily}}
            for (k, v) in &top {
                if v.get("temps").is_some() {
                    h.temps.insert(k.clone(), series(&v["temps"]));
                    h.daily.insert(k.clone(), json!({
                        "poh_daily": v.get("poh_daily").cloned().unwrap_or(json!({})),
                        "written_daily": v.get("written_daily").cloned().unwrap_or(json!({})),
                    }));
                }
            }
            h.dirty = true;
        }
        h
    }

    /// Remember the first power-on hours / bytes written value of each day.
    fn note_daily(&mut self, key: &str, poh: Option<u64>, written: Option<u64>) {
        let today = day_of(now());
        let e = self.daily.entry(key.to_string()).or_insert_with(|| json!({"poh_daily": {}, "written_daily": {}}));
        for (field, val) in [("poh_daily", poh), ("written_daily", written)] {
            let Some(val) = val else { continue };
            if !e[field].is_object() {
                e[field] = json!({});
            }
            let m = e[field].as_object_mut().expect("object");
            if !m.contains_key(&today) {
                m.insert(today.clone(), json!(val));
                let mut days: Vec<String> = m.keys().cloned().collect();
                days.sort();
                for old in days.iter().take(days.len().saturating_sub(DAILY_KEEP_DAYS)) {
                    m.remove(old);
                }
                self.dirty = true;
            }
        }
    }

    /// Hours on and bytes written per day (last 14 days) and today.
    fn usage(&self, key: &str, poh: Option<u64>, written: Option<u64>) -> Value {
        let e = self.daily.get(key);
        let series = |field: &str, current: Option<u64>| -> std::collections::BTreeMap<String, u64> {
            let mut out = std::collections::BTreeMap::new();
            let Some(m) = e.and_then(|e| e[field].as_object()) else { return out };
            let mut days: Vec<(&String, u64)> = m.iter().filter_map(|(k, v)| Some((k, v.as_u64()?))).collect();
            days.sort();
            for (i, (day, v)) in days.iter().enumerate() {
                let next = days.get(i + 1).map(|x| x.1).or(current);
                if let Some(n) = next {
                    out.insert((*day).clone(), n.saturating_sub(*v));
                }
            }
            out
        };
        let hours = series("poh_daily", poh);
        let wr = series("written_daily", written);
        let today = day_of(now());
        let mut all: Vec<&String> = hours.keys().chain(wr.keys()).collect();
        all.sort();
        all.dedup();
        let days: Vec<Value> = all.iter().rev().take(14).rev()
            .map(|d| json!({"date": d, "hours": hours.get(*d), "written": wr.get(*d)}))
            .collect();
        json!({"today_hours": hours.get(&today), "today_written": wr.get(&today), "days": days})
    }

    /// Remember a finished test for the trend (the last TEST_LOG_KEEP per disk).
    fn log_test(&mut self, key: &str, entry: Value) {
        let e = self.test_log.entry(key.to_string()).or_insert_with(|| json!([]));
        if !e.is_array() {
            *e = json!([]);
        }
        let a = e.as_array_mut().expect("array");
        a.push(entry);
        let extra = a.len().saturating_sub(TEST_LOG_KEEP);
        a.drain(..extra);
        self.dirty = true;
    }

    /// Count bytes read / written by a drive without SMART counters from the OS counters
    /// (`w_raw` / `r_raw`, since the drive was plugged in or the system started). A
    /// counter lower than last time was reset: all of it is new.
    fn note_usage(&mut self, key: &str, counters: Option<(u64, u64)>, connected: bool) {
        let t = now();
        let e = self.usage.entry(key.to_string()).or_insert_with(|| json!({"first_seen": t, "connections": 0, "written": 0, "read": 0}));
        e["last_seen"] = json!(t);
        if connected {
            e["connections"] = json!(e["connections"].as_u64().unwrap_or(0) + 1);
        }
        if let Some((r, w)) = counters {
            for (raw, total, v) in [("r_raw", "read", r), ("w_raw", "written", w)] {
                let last = e[raw].as_u64();
                let add = match last {
                    Some(l) if v >= l => v - l,
                    _ => v,
                };
                if e["counted_since"].is_null() {
                    e["counted_since"] = json!(t);
                }
                e[total] = json!(e[total].as_u64().unwrap_or(0) + add);
                e[raw] = json!(v);
            }
        }
        self.dirty = true;
    }

    fn add(&mut self, key: &str, ts: u64, v: i64) {
        let q = self.temps.entry(key.to_string()).or_default();
        q.push_back((ts, v));
        while q.front().map(|p| p.0 + HISTORY_KEEP < ts).unwrap_or(false) {
            q.pop_front();
        }
        self.dirty = true;
    }

    fn series(&self, key: &str) -> Vec<Value> {
        self.temps.get(key).map(|q| q.iter().map(|(t, v)| json!([t, v])).collect()).unwrap_or_default()
    }

    fn minmax(&self, key: &str) -> (Option<i64>, Option<i64>) {
        let cutoff = now().saturating_sub(HISTORY_KEEP);
        let vals = self.temps.get(key).map(|q| q.iter().filter(|p| p.0 >= cutoff).map(|p| p.1).collect::<Vec<_>>()).unwrap_or_default();
        (vals.iter().min().copied(), vals.iter().max().copied())
    }

    fn save(&mut self) {
        if !self.dirty {
            return;
        }
        let cutoff = now().saturating_sub(HISTORY_KEEP);
        self.temps.retain(|_, q| q.back().map(|p| p.0 >= cutoff).unwrap_or(false));
        let map: serde_json::Map<String, Value> = self.temps.iter()
            .map(|(k, q)| (k.clone(), Value::Array(q.iter().map(|(t, v)| json!([t, v])).collect())))
            .collect();
        let doc = json!({
            "temps": map, "read_tests": self.read_tests, "daily": self.daily,
            "tests": self.tests, "test_log": self.test_log, "usage": self.usage,
        }).to_string();
        if atomic_write(&paths::history_file(), &doc).is_ok() {
            self.dirty = false;
        }
    }
}

/// Read and delete a request file.
fn take_request(p: &Path) -> Option<Value> {
    let req = fs::symlink_metadata(p).ok()
        .filter(|m| m.is_file() && m.len() <= 16 << 10)
        .and_then(|_| fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str::<Value>(&s).ok());
    let _ = fs::remove_file(p);
    req
}

/// `disk-guardian --authorize <hex>`: started by the app through the administrator prompt
/// (UAC / polkit), hands a request that writes to a drive to the collector.
pub fn authorize(hex: &str) -> Result<(), String> {
    let bytes: Vec<u8> = (0..hex.len() / 2).filter_map(|i| u8::from_str_radix(hex.get(i * 2..i * 2 + 2)?, 16).ok()).collect();
    let mut req: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if req["action"] != "surface" {
        return Err("not a surface test".into());
    }
    // a drive password must not be in the command line, which other programs can read
    if let Some(file) = req["secret_file"].as_str().map(PathBuf::from) {
        let ok = fs::symlink_metadata(&file).is_ok_and(|m| m.is_file() && m.len() <= 1024);
        let secret = if ok { fs::read_to_string(&file).map_err(|e| e.to_string())? } else { return Err("no secret".into()) };
        req["options"]["secret"] = json!(secret);
        req["secret_file"] = Value::Null;
    }
    let dir = paths::authorized_dir();
    // under another name first: the collector must not see half a file
    let (tmp, file) = (dir.join(format!("req-{}.part", std::process::id())), dir.join(format!("req-{}.json", std::process::id())));
    fs::write(&tmp, req.to_string()).and_then(|()| fs::rename(&tmp, &file)).map_err(|e| e.to_string())
}

fn atomic_write(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)
}

// ------------------------------------------------------------------ disks

/// What a request is going to do to a disk.
#[derive(Clone, Copy, PartialEq)]
enum Change {
    Repair,
    Wipe,
    Unlock,
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
struct Disk {
    path: String,
    dev_type: Option<String>,
    key: String,
    kind: &'static str,
    media: &'static str,
    raw: Option<Value>,
    smart_updated: Option<u64>,
    smart_checked: Option<u64>,
    next_scan: u64,
    error: Option<String>,
    error_detail: Option<String>,
    standby: bool,
    temp: Option<i64>,
    temp_source: Option<&'static str>,
    temp_updated: Option<u64>,
    last_temp_read: u64,
    last_request: Option<Value>,
    last_test_request: u64,
    wake_failed: u64,
    /// NVMe identify data (static, read once)
    identify: Option<Value>,
    identify_tried: bool,
    /// a self-encrypting drive: {kind, enabled, locked, psid}; null for others
    tcg: Option<Value>,
    // Linux (lsblk / sysfs): block info, file systems, partition layout, btrfs
    block: Value,
    filesystems: Value,
    partitions: Value,
    btrfs: Value,
    knames: HashSet<String>,
    btrfs_mounts: Vec<String>,
    hwmon: Option<PathBuf>,
    last_hwmon: u64,
    /// a SMART read is running on the worker thread
    scanning: bool,
    /// Windows: SMART data comes from the storage driver (smartctl cannot reach the disk)
    native: bool,
    /// a disk behind a RAID controller: {controller, bay, array, label, source} (raid.rs)
    member: Option<Value>,
    /// its data comes from the RAID controller's tool (ssacli), never from smartctl
    external: bool,
    /// a RAID controller's logical drive: no SMART of its own, its disks have it
    volume: bool,
    /// a software array (md, ZFS pool): not a disk the OS lists, added by the RAID scan
    synthetic: bool,
}

impl Disk {
    fn new(path: String, dev_type: Option<String>) -> Self {
        let kind = if path.contains("nvme") || dev_type.as_deref() == Some("nvme") { "nvme" } else { "ssd" };
        Disk {
            key: path.clone(), path, dev_type, kind, media: "ssd", raw: None,
            smart_updated: None, smart_checked: None, next_scan: 0, error: None, error_detail: None,
            standby: false, temp: None, temp_source: None, temp_updated: None, last_temp_read: 0,
            last_request: None, last_test_request: 0, wake_failed: 0,
            identify: None, identify_tried: false, tcg: None,
            block: Value::Null, filesystems: json!([]), partitions: Value::Null, btrfs: json!([]),
            knames: HashSet::new(), btrfs_mounts: Vec::new(), hwmon: None, last_hwmon: 0,
            scanning: false, native: false, member: None, external: false, volume: false, synthetic: false,
        }
    }

    /// Same rules as the UI (normalize.js classify); used for the tray thresholds.
    fn classify(&mut self) {
        let Some(js) = self.raw.as_ref() else { return };
        let proto = js.pointer("/device/protocol").and_then(Value::as_str).unwrap_or("");
        let model = format!("{} {} {}",
            js.get("model_name").and_then(Value::as_str).unwrap_or(""),
            js.get("scsi_vendor").and_then(Value::as_str).unwrap_or(""),
            js.get("scsi_product").and_then(Value::as_str).unwrap_or("")).to_lowercase();
        let usb = self.dev_type.as_deref().map(|t| t.starts_with("usb") || t.starts_with("snt")).unwrap_or(false)
            || self.block["tran"] == "usb";
        let media = match js.get("rotation_rate").and_then(Value::as_i64) {
            Some(r) if r > 0 => "hdd",
            Some(_) => "ssd",
            None if self.block["rota"] == true => "hdd",
            None => "ssd",
        };
        let (kind, media) = if proto == "NVMe" || self.path.contains("nvme") {
            ("nvme", "ssd")
        } else if VIRTUAL_HINTS.iter().any(|h| model.contains(h)) {
            ("virtual", media)
        } else if proto == "SCSI" && !usb {
            ("sas", media)
        } else {
            (media, media)
        };
        self.kind = kind;
        self.media = media;
        if let Some(serial) = js.get("serial_number").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            self.key = serial.to_string();
        }
    }

    /// Linux: refresh lsblk details (partitions change, USB disks come and go).
    #[cfg(target_os = "linux")]
    fn update_block(&mut self, n: &Value) {
        self.block = crate::linux::block_info(n);
        let (fs_list, knames, bmounts) = crate::linux::filesystems(n);
        self.filesystems = fs_list;
        self.knames = knames;
        self.btrfs_mounts = bmounts;
        self.partitions = crate::linux::partition_layout(n);
        if self.hwmon.is_none() {
            self.hwmon = crate::linux::find_hwmon(self.path.trim_start_matches("/dev/"));
        }
        if self.raw.is_none() {
            if let Some(serial) = self.block["serial"].as_str() {
                self.key = serial.to_string();
            }
            if self.block["rota"] == true {
                self.media = "hdd";
                self.kind = "hdd";
            }
            if self.path.starts_with("/dev/nvme") {
                self.kind = "nvme";
            }
        }
    }
}

// ------------------------------------------------------------------ Windows disk map

/// Windows names disks "Disk 0, 1, ..." with drive letters; smartctl uses /dev/sdX
/// (= PhysicalDriveN) or /dev/nvmeN. Ask Windows for the disks with their volumes.
#[cfg(windows)]
fn windows_disks() -> Vec<Value> {
    // Disk errors from the System log of the last 30 days, per disk number and event id:
    // 7 = bad block, 11 = controller error, 51 = error during paging, 153 = retried I/O.
    // The device path (\Device\HarddiskN\DRn) is an event property, so this works on any UI language.
    // A removable drive gets another disk number N when it is plugged in again, so its
    // errors are also counted per device object (DRn: new on every connection) and
    // since boot (`events_dr`); see removable_events().
    const PS: &str = "$ErrorActionPreference='SilentlyContinue'; $ev=@{}; $evd=@{}; \
        $boot=(Get-CimInstance Win32_OperatingSystem).LastBootUpTime; \
        Get-WinEvent -FilterHashtable @{LogName='System';ProviderName='disk';Id=7,11,51,153;StartTime=(Get-Date).AddDays(-30)} -MaxEvents 5000 \
        | ForEach-Object { $t=($_.Properties | ForEach-Object { [string]$_.Value }) -join ' '; \
          if ($t -match 'Harddisk(\\d+)(\\\\DR(\\d+))?') { $k=\"$($Matches[1])-$($_.Id)\"; $ev[$k] = 1 + [int]$ev[$k]; \
            if ($Matches[3]) { $b=[int]($_.TimeCreated -ge $boot); $k2=\"$($Matches[1])|$($Matches[3])|$($_.Id)|$b\"; $evd[$k2] = 1 + [int]$evd[$k2] } } }; \
        @(Get-Disk | ForEach-Object { $n=$_.Number; \
        [pscustomobject]@{number=$n; serial=([string]$_.SerialNumber).Trim(); model=$_.FriendlyName; size=$_.Size; \
        bus_type=[string]$_.BusType; health=[string]$_.HealthStatus; status=($_.OperationalStatus -join ', '); \
        events=[pscustomobject]@{bad_blocks=[int]$ev[\"$n-7\"]; controller=[int]$ev[\"$n-11\"]; paging=[int]$ev[\"$n-51\"]; retried=[int]$ev[\"$n-153\"]}; \
        events_dr=@($evd.Keys | Where-Object { $_.StartsWith(\"$n|\") } | ForEach-Object { $p=$_ -split '[|]'; \
          [pscustomobject]@{dr=[int]$p[1]; id=[int]$p[2]; boot=[int]$p[3]; count=$evd[$_]} }); \
        volumes=@(Get-Partition -DiskNumber $n | Where-Object DriveLetter | ForEach-Object { $v = $_ | Get-Volume; \
        [pscustomobject]@{letter=\"$($_.DriveLetter):\"; label=$v.FileSystemLabel; fs=$v.FileSystem; size=$v.Size; free=$v.SizeRemaining; health=[string]$v.HealthStatus} }) } }) \
        | ConvertTo-Json -Depth 5 -Compress";
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", PS]);
    let (_, out) = run_capture(cmd, Duration::from_secs(60));
    let mut list = match serde_json::from_str::<Value>(out.trim()) {
        Ok(Value::Array(a)) => a,
        Ok(v @ Value::Object(_)) => vec![v],
        _ => Vec::new(),
    };
    for d in &mut list {
        if matches!(d["bus_type"].as_str(), Some("USB" | "SD" | "MMC")) {
            let dr = d["number"].as_u64().and_then(|n| crate::windisk::dr_number(n as u32));
            d["events"] = removable_events(&d["events_dr"], dr);
        }
        if let Some(o) = d.as_object_mut() {
            o.remove("events_dr");
        }
    }
    list
}

/// Disk errors of a removable drive: only those logged for its device object now (`dr`)
/// since boot. Its disk number has belonged to other drives before (and the DR numbers
/// start again after a reboot), so older errors may be another drive's.
#[cfg_attr(not(windows), allow(dead_code))]
fn removable_events(events_dr: &Value, dr: Option<u32>) -> Value {
    let count = |id: u64| -> u64 {
        events_dr.as_array().into_iter().flatten()
            .filter(|e| dr.is_some_and(|m| e["dr"].as_u64() == Some(u64::from(m))) && e["id"].as_u64() == Some(id) && e["boot"] == 1)
            .filter_map(|e| e["count"].as_u64())
            .sum()
    };
    json!({"bad_blocks": count(7), "controller": count(11), "paging": count(51), "retried": count(153)})
}

#[cfg(not(windows))]
fn windows_disks() -> Vec<Value> {
    Vec::new()
}

/// Static hardware details per Windows disk number: SCSI location, media type and the
/// parent controller (name, PCI ids, PCIe link speed / width). Takes a few seconds,
/// so it only runs again when the set of disks changes.
#[cfg(windows)]
fn windows_hw() -> Vec<Value> {
    const PS: &str = "$ErrorActionPreference='SilentlyContinue'; \
        @(Get-CimInstance Win32_DiskDrive | ForEach-Object { $d=$_; \
        $par=(Get-PnpDeviceProperty -InstanceId $d.PNPDeviceID -KeyName DEVPKEY_Device_Parent).Data; $p=@{}; \
        if ($par) { foreach ($k in 'DEVPKEY_Device_FriendlyName','DEVPKEY_Device_DeviceDesc','DEVPKEY_Device_HardwareIds','DEVPKEY_PciDevice_CurrentLinkSpeed','DEVPKEY_PciDevice_CurrentLinkWidth','DEVPKEY_PciDevice_MaxLinkSpeed','DEVPKEY_PciDevice_MaxLinkWidth','DEVPKEY_Device_LocationInfo') { \
        $p[$k]=(Get-PnpDeviceProperty -InstanceId $par -KeyName $k).Data } }; \
        [pscustomobject]@{number=[int]$d.Index; scsi_bus=$d.SCSIBus; scsi_target=$d.SCSITargetId; scsi_lun=$d.SCSILogicalUnit; \
        media=[string]$d.MediaType; interface=[string]$d.InterfaceType; \
        controller=$(if ($p.DEVPKEY_Device_FriendlyName) { $p.DEVPKEY_Device_FriendlyName } else { $p.DEVPKEY_Device_DeviceDesc }); \
        hwid=[string](@($p.DEVPKEY_Device_HardwareIds)[0]); location=$p.DEVPKEY_Device_LocationInfo; \
        link_speed=$p.DEVPKEY_PciDevice_CurrentLinkSpeed; link_width=$p.DEVPKEY_PciDevice_CurrentLinkWidth; \
        max_link_speed=$p.DEVPKEY_PciDevice_MaxLinkSpeed; max_link_width=$p.DEVPKEY_PciDevice_MaxLinkWidth } }) \
        | ConvertTo-Json -Depth 3 -Compress";
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", PS]);
    let (_, out) = run_capture(cmd, Duration::from_secs(60));
    match serde_json::from_str::<Value>(out.trim()) {
        Ok(Value::Array(a)) => a,
        Ok(v @ Value::Object(_)) => vec![v],
        _ => Vec::new(),
    }
}

#[cfg(not(windows))]
fn windows_hw() -> Vec<Value> {
    Vec::new()
}

fn norm_serial(s: &str) -> String {
    s.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_uppercase()
}

/// "/dev/sdb" -> 1, "/dev/sdaa" -> 26
fn sd_index(path: &str) -> Option<i64> {
    let letters = path.strip_prefix("/dev/sd")?;
    if letters.is_empty() || !letters.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    Some(letters.bytes().fold(0i64, |acc, b| acc * 26 + i64::from(b - b'a' + 1)) - 1)
}

/// Native disk list (instant) with what only PowerShell knows (health, event log,
/// volume health) added by disk number / drive letter.
fn merge_windows(native: &[Value], ps: &[Value]) -> Vec<Value> {
    if native.is_empty() {
        return ps.to_vec();
    }
    let mut out: Vec<Value> = native.iter().map(|n| {
        let mut d = n.clone();
        if let Some(p) = ps.iter().find(|p| p["number"] == n["number"]) {
            for k in ["health", "status", "events"] {
                d[k] = p[k].clone();
            }
            if d["serial"].as_str().map_or(true, str::is_empty) {
                d["serial"] = p["serial"].clone();
            }
            if let (Some(vols), Some(pvols)) = (d["volumes"].as_array_mut(), p["volumes"].as_array()) {
                for v in vols.iter_mut() {
                    if let Some(pv) = pvols.iter().find(|pv| pv["letter"] == v["letter"]) {
                        v["health"] = pv["health"].clone();
                    }
                }
            }
        }
        d
    }).collect();
    out.extend(ps.iter().filter(|p| !native.iter().any(|n| n["number"] == p["number"])).cloned());
    out
}

/// None: no answer this time (keep the last list).
#[cfg(windows)]
fn native_disks() -> Option<Vec<Value>> {
    // the storage driver answers in milliseconds; a thread guards against a stuck
    // device, and while one is stuck no new one is started
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::SeqCst) {
        return None;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(crate::windisk::list());
        BUSY.store(false, Ordering::SeqCst);
    });
    rx.recv_timeout(Duration::from_secs(5)).ok()
}

#[cfg(not(windows))]
fn native_disks() -> Option<Vec<Value>> {
    None
}

/// Max SMART reads at the same time (each on a different disk).
const PARALLEL_SCANS: usize = 4;
/// Max temperature reads at the same time; a disk that is being benchmarked never waits.
const PARALLEL_TEMPS: usize = 8;
/// Windows: how often the native disk list is checked for added / removed disks.
const NATIVE_POLL: u64 = 3;
/// Windows: how often the PowerShell query (health, event log) runs again.
const PS_INTERVAL: u64 = 60;
/// ... while a disk does not answer: every query waits for it, and keeps it busy.
const PS_INTERVAL_STUCK: u64 = 600;

/// How often the RAID controllers are asked again (disks behind them, ssacli data).
const RAID_INTERVAL: u64 = 300;

/// 1 -> "b", 26 -> "aa" (inverse of sd_index)
fn sd_letters(mut n: i64) -> String {
    let mut s = Vec::new();
    loop {
        s.push(b'a' + (n % 26) as u8);
        n = n / 26 - 1;
        if n < 0 {
            break;
        }
    }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

/// The mount points in a /proc/<pid>/mountinfo (blanks are written as \040 there).
fn mount_points(text: &str) -> HashSet<String> {
    text.lines().filter_map(|l| l.split(' ').nth(4))
        .map(|m| m.replace("\\040", " ").replace("\\011", "\t").replace("\\012", "\n").replace("\\134", "\\"))
        .collect()
}

pub struct Collector {
    cfg: Config,
    smartctl: Smartctl,
    /// merged Windows disk list (native + PowerShell)
    win_disks: Vec<Value>,
    win_native: Vec<Value>,
    /// Windows: the running `smartctl --scan`, and what the last one found
    scan_job: Option<thread::JoinHandle<Vec<(String, Option<String>)>>>,
    /// temperature reads that are running: path -> worker
    temp_jobs: HashMap<String, thread::JoinHandle<Value>>,
    scan_found: Vec<(String, Option<String>)>,
    win_ps: Vec<Value>,
    win_ps_last: u64,
    win_hw: Vec<Value>,
    /// disk numbers + serials the hardware details were read for (a swapped USB drive
    /// can get the number of the one before)
    win_hw_sig: String,
    /// running Windows disk query: (disks, hardware details when re-read)
    win_job: Option<thread::JoinHandle<(Vec<Value>, Option<Vec<Value>>, String)>>,
    /// hardware RAID controllers and the disks behind them (raid.rs)
    raid: Vec<crate::raid::Controller>,
    /// Windows: logical drives are there but not the tool that shows their disks
    raid_tools_missing: Vec<&'static str>,
    raid_job: Option<thread::JoinHandle<Option<crate::raid::Scan>>>,
    raid_last: u64,
    /// running / just finished read tests: disk key -> (live state, stop flag)
    read_tests: HashMap<String, (Arc<Mutex<Value>>, Arc<AtomicBool>)>,
    /// running / just finished flash tests and quick fixes: disk key -> (type, live state, stop flag)
    jobs: HashMap<String, (&'static str, Arc<Mutex<Value>>, Arc<AtomicBool>)>,
    /// keys of the drives without SMART counters seen at the last usage sample
    present: HashSet<String>,
    disks: HashMap<String, Disk>,
    history: History,
    smart_log: crate::smartlog::SmartLog,
    wake: HashSet<String>,
    last_refresh: u64,
    started: u64,
    dirty: bool,
}

impl Collector {
    fn new(exe: PathBuf) -> Self {
        #[allow(unused_mut)]
        let mut cfg = Config::default();
        #[cfg(target_os = "linux")]
        crate::linux::load_config(&mut cfg);
        Collector {
            cfg,
            smartctl: Smartctl { exe },
            win_disks: Vec::new(),
            win_native: Vec::new(),
            scan_job: None,
            temp_jobs: HashMap::new(),
            scan_found: Vec::new(),
            win_ps: Vec::new(),
            win_ps_last: 0,
            win_hw: Vec::new(),
            win_hw_sig: String::new(),
            win_job: None,
            raid: Vec::new(),
            raid_tools_missing: Vec::new(),
            raid_job: None,
            raid_last: 0,
            read_tests: HashMap::new(),
            jobs: HashMap::new(),
            present: HashSet::new(),
            disks: HashMap::new(),
            history: History::load(),
            smart_log: crate::smartlog::SmartLog::new(paths::smart_log_dir(), paths::smart_public_dir()),
            wake: HashSet::new(),
            last_refresh: 0,
            started: now(),
            dirty: true,
        }
    }

    fn discover(&mut self) {
        #[cfg(target_os = "linux")]
        {
            let nodes = crate::linux::lsblk_disks(&self.cfg.ignore);
            if nodes.is_empty() && !self.disks.is_empty() {
                return; // a failed lsblk must not drop every disk
            }
            let path_of = |n: &Value| n["path"].as_str().map(str::to_string)
                .unwrap_or_else(|| format!("/dev/{}", n["name"].as_str().unwrap_or("")));
            let paths: HashSet<String> = nodes.iter().map(path_of).collect();
            let before = self.disks.len();
            // disks behind a RAID controller come and go with the controller scan
            self.disks.retain(|p, d| paths.contains(p) || d.member.is_some() || d.synthetic);
            if self.disks.len() != before {
                self.dirty = true;
            }
            for n in &nodes {
                let path = path_of(n);
                let d = self.disks.entry(path.clone()).or_insert_with(|| {
                    log(&format!("disk found: {path}"));
                    Disk::new(path.clone(), None)
                });
                d.update_block(n);
            }
            self.dirty = true;
            return;
        }
        #[allow(unreachable_code)]
        self.refresh_native();
        self.poll_windows(false);
        let mut found = self.scan_disks();
        // Windows: disks smartctl --scan does not list (some USB bridges, RAID / RST
        // setups) are still physical drives Windows knows: /dev/sdX = PhysicalDriveN,
        // and the SMART read probes the -d type. Devices smartctl names otherwise
        // (/dev/csmi0,0, ...) may be the same disks, so only the surplus is added.
        if cfg!(windows) {
            let covered: HashSet<i64> = found.iter().filter_map(|f| sd_index(&f.0)).collect();
            let other = found.iter().filter(|f| sd_index(&f.0).is_none()).count();
            let missing: Vec<i64> = self.win_native.iter()
                .filter_map(|x| x["number"].as_i64())
                .filter(|n| !covered.contains(n))
                .collect();
            if missing.len() > other {
                for n in missing {
                    found.push((format!("/dev/sd{}", sd_letters(n)), None));
                }
            }
        }
        if found.is_empty() && !self.disks.is_empty() {
            return; // a failed scan must not drop every disk
        }
        let names: HashSet<&String> = found.iter().map(|f| &f.0).collect();
        let before = self.disks.len();
        self.disks.retain(|p, d| names.contains(p) || d.member.is_some() || d.synthetic);
        if self.disks.len() != before {
            self.dirty = true;
        }
        for (path, t) in found {
            if !self.disks.contains_key(&path) {
                log(&format!("disk found: {path} ({})", t.as_deref().unwrap_or("auto")));
                self.disks.insert(path.clone(), Disk::new(path, t));
                self.dirty = true;
            }
        }
    }

    /// `smartctl --scan`. On Windows it asks every drive: one that does not answer holds it
    /// up for a minute, so it runs on its own thread. Until it is done, the last result
    /// counts, and `discover` adds the disks Windows knows.
    fn scan_disks(&mut self) -> Vec<(String, Option<String>)> {
        if !cfg!(windows) {
            return self.smartctl.scan();
        }
        // with a drive that is known not to answer, waiting is no use
        let limit = if self.win_native.iter().any(|d| d["stuck"] == true) { 0 } else { 5 };
        for (last, wait) in [(false, 0u64), (true, limit)] {
            let sc = self.smartctl.clone();
            let job = self.scan_job.get_or_insert_with(|| thread::spawn(move || sc.scan()));
            let started = Instant::now();
            while !job.is_finished() && started.elapsed().as_secs() < wait {
                thread::sleep(Duration::from_millis(20));
            }
            if !job.is_finished() {
                continue;
            }
            // empty: a failed scan
            let found = self.scan_job.take().and_then(|h| h.join().ok()).unwrap_or_default();
            if !found.is_empty() {
                self.scan_found = found;
                if last {
                    return self.scan_found.clone();
                }
            }
        }
        // an old result: without the disks that are gone
        let here: HashSet<i64> = self.win_native.iter().filter_map(|x| x["number"].as_i64()).collect();
        self.scan_found.iter().filter(|f| here.is_empty() || sd_index(&f.0).map_or(true, |n| here.contains(&n))).cloned().collect()
    }

    /// Windows disk numbers / drive letters / event log come from PowerShell, which can
    /// take a long time on some systems: it runs on its own thread and the result is
    /// picked up later. `wait`: block until it is done (`--once`).
    /// Windows: re-read the native disk list (milliseconds). Returns true when the set
    /// of disks changed (plugged in / removed).
    fn refresh_native(&mut self) -> bool {
        if !cfg!(windows) {
            return false;
        }
        let Some(list) = native_disks() else { return false };
        let sig = |l: &[Value]| l.iter().map(|x| format!("{}|{}|{}", x["number"], x["serial"], x["size"])).collect::<Vec<_>>();
        let changed = sig(&list) != sig(&self.win_native);
        if list != self.win_native {
            self.win_native = list;
            self.win_disks = merge_windows(&self.win_native, &self.win_ps);
            self.dirty = true;
        }
        if changed {
            self.win_ps_last = 0; // new disk: health / event log / hardware details now
        }
        changed
    }

    fn poll_windows(&mut self, wait: bool) {
        // the query asks every disk: a drive that is being unlocked is not disturbed
        if self.win_job.is_none() && self.jobs.values().any(|(kind, st, _)| *kind == "unlock" && st.lock().unwrap()["running"] == true) {
            return;
        }
        if !cfg!(windows) {
            return;
        }
        if self.win_job.as_ref().is_some_and(|h| wait || h.is_finished()) {
            if let Some(Ok((win, hw, sig))) = self.win_job.take().map(|h| h.join()) {
                if !win.is_empty() {
                    self.win_ps = win;
                    self.win_disks = merge_windows(&self.win_native, &self.win_ps);
                    self.dirty = true;
                }
                if let Some(hw) = hw.filter(|h| !h.is_empty()) {
                    self.win_hw = hw;
                    self.win_hw_sig = sig;
                }
            }
            return;
        }
        if self.win_job.is_some() || (!wait && now().saturating_sub(self.win_ps_last) < if self.win_native.iter().any(|d| d["stuck"] == true) { PS_INTERVAL_STUCK } else { PS_INTERVAL }) {
            return;
        }
        self.win_ps_last = now();
        let known = self.win_hw_sig.clone();
        self.win_job = Some(thread::spawn(move || {
            let started = Instant::now();
            let win = windows_disks();
            let mut ids: Vec<String> = win.iter().map(|x| format!("{}:{}", x["number"], x["serial"])).collect();
            ids.sort();
            let sig = ids.join(",");
            let hw = (!win.is_empty() && (known.is_empty() || sig != known)).then(windows_hw);
            if started.elapsed().as_secs() >= 20 {
                log(&format!("Windows disk query took {} s", started.elapsed().as_secs()));
            }
            (win, hw, sig)
        }));
        if wait {
            self.poll_windows(true);
        }
    }

    /// RAID: look for controllers, arrays and the disks in them on a worker thread
    /// (the controller tools can take many seconds). `wait`: block until done (`--once`).
    fn poll_raid(&mut self, wait: bool) {
        if self.raid_job.as_ref().is_some_and(|h| wait || h.is_finished()) {
            if let Some(Ok(Some(scan))) = self.raid_job.take().map(|h| h.join()) {
                self.apply_raid(scan);
            }
            return;
        }
        let t = now();
        if self.raid_job.is_some() || (!wait && t.saturating_sub(self.raid_last) < RAID_INTERVAL) {
            return;
        }
        self.raid_last = t;
        let win: Vec<(i64, String, u64, String)> = self.win_disks.iter().filter_map(|x| Some((
            x["number"].as_i64()?, x["model"].as_str().unwrap_or("").to_string(),
            x["size"].as_u64().unwrap_or(0), x["bus_type"].as_str().unwrap_or("").to_string(),
        ))).collect();
        // Windows: nothing to ask without a RAID disk or a controller tool (the disk list
        // may still be on its way: look again soon)
        if cfg!(windows) && !wait && self.raid.is_empty()
            && !win.iter().any(|(_, m, _, bus)| bus == "RAID" || crate::raid::is_logical_model(m))
            && crate::raid::find_ssacli().is_none() && crate::raid::find_storcli().is_none() {
            self.raid_last = t.saturating_sub(RAID_INTERVAL - 30);
            return;
        }
        let inp = crate::raid::Input {
            smartctl: self.smartctl.exe.clone(),
            paths: self.disks.values().filter(|d| d.member.is_none() && !d.synthetic).map(|d| d.path.clone()).collect(),
            win,
        };
        self.raid_job = Some(thread::spawn(move || crate::raid::scan(&inp)));
        if wait {
            self.poll_raid(true);
        }
    }

    /// Add / update / drop the disks behind RAID controllers (Linux: then read with
    /// smartctl like any disk; Windows: the controller tool's data is their SMART data)
    /// and the software arrays (md, ZFS), which are not disks the OS lists.
    fn apply_raid(&mut self, scan: crate::raid::Scan) {
        let t = now();
        let mut keep = HashSet::new();
        for c in &scan.controllers {
            for l in c.logicals.iter().filter(|l| l.virtual_volume) {
                let Some(dev) = l.dev.clone() else { continue };
                keep.insert(dev.clone());
                let d = self.disks.entry(dev.clone()).or_insert_with(|| {
                    log(&format!("RAID array found: {dev} ({})", l.level.as_deref().unwrap_or("?")));
                    Disk::new(dev.clone(), None)
                });
                d.synthetic = true;
                d.volume = true;
                d.kind = "raid";
            }
            for m in c.members.iter().filter(|m| !m.existing) {
                keep.insert(m.path.clone());
                let info = json!({
                    "controller": c.name, "slot": c.slot, "bay": m.bay, "array": m.array, "status": m.status,
                    "label": format!("{} · {}", c.short(), m.bay),
                    "source": m.js.as_ref().and_then(|j| j.pointer("/device/type")).and_then(Value::as_str).unwrap_or("smartctl"),
                });
                let d = self.disks.entry(m.path.clone()).or_insert_with(|| {
                    log(&format!("disk behind {} found: {} ({})", c.name, m.bay, m.serial.as_deref().unwrap_or("no serial number")));
                    let mut d = Disk::new(m.path.clone(), m.dev_type.clone());
                    if let Some(s) = m.serial.as_deref().map(norm_serial).filter(|s| s.len() >= 4) {
                        d.key = s;
                    }
                    d
                });
                d.member = Some(info);
                if let Some(js) = &m.js {
                    d.external = true;
                    d.error = None;
                    d.error_detail = None;
                    d.standby = false;
                    d.smart_updated = Some(t);
                    d.smart_checked = Some(t);
                    d.next_scan = u64::MAX;
                    if let Some(temp) = temp_from(js) {
                        d.temp = Some(temp);
                        d.temp_source = Some("smart");
                        d.temp_updated = Some(t);
                    }
                    d.raw = Some(js.clone());
                    d.classify();
                    let (poh, written) = poh_written(js);
                    self.history.note_daily(&d.key, poh, written);
                }
            }
        }
        let before = self.disks.len();
        self.disks.retain(|p, d| (d.member.is_none() && !d.synthetic) || keep.contains(p));
        if self.disks.len() != before {
            log("a RAID array or a disk behind a RAID controller is gone");
        }
        for tool in &scan.tools_missing {
            if !self.raid_tools_missing.contains(tool) {
                log(&format!("a RAID logical drive is there, but not {tool}: its disks cannot be seen"));
            }
        }
        self.raid = scan.controllers;
        self.raid_tools_missing = scan.tools_missing;
        self.mark_volumes();
        self.dirty = true;
    }

    /// The RAID controller and logical drive a disk is, if it is one.
    fn raid_logical(&self, d: &Disk) -> Option<(&crate::raid::Controller, &crate::raid::Logical)> {
        if d.member.is_some() {
            return None;
        }
        let num = if cfg!(windows) { self.windows_info(d)["number"].as_i64() } else { None };
        self.raid.iter().find_map(|c| c.logicals.iter()
            .find(|l| (l.dev.is_some() && l.dev.as_deref() == Some(d.path.as_str())) || (num.is_some() && l.disk_number == num))
            .map(|l| (c, l)))
    }

    /// Logical drives have no SMART of their own: they are not read (their disks are).
    fn mark_volumes(&mut self) {
        let vols: Vec<(String, bool)> = self.disks.iter().map(|(p, d)| {
            let model = self.windows_info(d)["model"].as_str().unwrap_or("").to_string();
            let blind = crate::raid::tool_for(&model).is_some_and(|t| self.raid_tools_missing.contains(&t));
            (p.clone(), d.synthetic || self.raid_logical(d).is_some() || blind)
        }).collect();
        for (p, v) in vols {
            if let Some(d) = self.disks.get_mut(&p) {
                if v && !d.volume {
                    log(&format!("{p} is a RAID logical drive: its health comes from the disks behind it"));
                }
                d.volume = v;
            }
        }
    }

    /// What a SMART read of `path` needs; None when the disk is gone.
    fn scan_req(&self, path: &str, wake: bool) -> Option<ScanReq> {
        let d = self.disks.get(path)?;
        Some(ScanReq {
            path: path.to_string(),
            dev_type: d.dev_type.clone(),
            wake,
            usb: d.block["tran"] == "usb",
            hdd: d.media == "hdd",
            never_read: d.smart_updated.is_none(),
            wake_failed: d.wake_failed,
            wake_first: self.cfg.wake_for_first_scan,
            identify: !d.identify_tried,
            tcg: if d.tcg.is_some() || d.member.is_some() || d.volume || d.synthetic {
                None
            } else if cfg!(windows) {
                self.windows_info(d)["number"].as_u64().and_then(|n| u32::try_from(n).ok()).map(Some)
            } else {
                Some(None)
            },
            btrfs_mounts: d.btrfs_mounts.clone(),
            knames: d.knames.clone(),
            // only NVMe is read through the driver: never ask a (maybe sleeping) hard disk
            win_number: if cfg!(windows) {
                let w = self.windows_info(d);
                w["number"].as_i64().filter(|_| w["media"] != "hdd" && d.media != "hdd")
            } else {
                None
            },
            native_first: d.native,
        })
    }

    /// Full SMART read in the calling thread (`--once`).
    fn scan_disk(&mut self, path: &str, wake: bool) {
        if let Some(req) = self.scan_req(path, wake) {
            let r = scan_io(&self.smartctl, req);
            self.apply_scan(r);
        }
    }

    /// Store the result of a SMART read (worker thread -> main loop).
    fn apply_scan(&mut self, r: ScanResult) {
        let ScanResult { path, rc, js, tried, found, woke, identify, tcg, btrfs, secs, native } = r;
        let path = path.as_str();
        if secs >= 20 {
            log(&format!("{path}: SMART read took {secs} s"));
        }
        let t = now();
        let msgs = messages(&js);
        let Some(d) = self.disks.get_mut(path) else { return };
        self.dirty = true;
        d.scanning = false;
        d.next_scan = t + self.cfg.smart_interval;
        d.smart_checked = Some(t);
        if !usable(rc, &js) && !is_standby(&msgs) {
            log(&format!("cannot read SMART data from {path}:\n  {}", tried.join("\n  ")));
            if woke {
                d.wake_failed = t;
            }
            d.error = Some("read_failed".into());
            d.error_detail = Some(tried.join("\n"));
            return;
        }
        if let Some(found) = found {
            d.dev_type = Some(found);
        }
        if is_standby(&msgs) {
            d.standby = true;
            d.temp = None;
            return;
        }
        if native && !d.native {
            log(&format!("{path}: smartctl cannot read this disk; using the Windows storage driver"));
        }
        d.native = native;
        d.error = None;
        d.error_detail = None;
        d.standby = false;
        d.smart_updated = Some(t);
        // a live kernel sensor (Linux hwmon) wins over the SMART snapshot
        if let Some(temp) = temp_from(&js).filter(|_| d.temp_source != Some("hwmon") || d.temp.is_none()) {
            d.temp = Some(temp);
            d.temp_source = Some("smart");
            d.temp_updated = Some(t);
        }
        if self_test_running(&js) {
            d.next_scan = t + SMART_INTERVAL_TESTING;
        }
        let (poh, written) = poh_written(&js);
        d.raw = Some(js);
        let old_key = d.key.clone();
        d.classify();
        if let Some(b) = btrfs {
            d.btrfs = b;
        }
        if let Some(id) = identify {
            d.identify_tried = true;
            if id.is_none() && d.kind == "nvme" {
                log(&format!("{path}: NVMe identify data not available"));
            }
            d.identify = id.or(d.identify.take());
        }
        d.tcg = tcg.or(d.tcg.take());
        let key = d.key.clone();
        self.history.note_daily(&key, poh, written);
        // a disk without a serial number is only known by its place: another one may take it
        if let Some(js) = d.raw.as_ref().filter(|_| key != d.path) {
            self.smart_log.note(&key, js, t, &day_of(t), (poh, written), self.history.minmax(&key));
        }
        self.move_tests(&old_key, &key);
    }

    /// The first SMART read gave a disk its serial number as key (or fix_keys did): a test
    /// that was started before goes on under the new one.
    fn move_tests(&mut self, old: &str, new: &str) {
        if old == new {
            return;
        }
        if let Some(t) = self.jobs.remove(old) {
            self.jobs.insert(new.to_string(), t);
        }
        if let Some(t) = self.read_tests.remove(old) {
            self.read_tests.insert(new.to_string(), t);
        }
    }

    fn temp_tick(&mut self, force: bool) {
        let t = now();
        // Linux: kernel hwmon sensors are cheap and never wake a disk
        #[cfg(target_os = "linux")]
        for d in self.disks.values_mut() {
            let Some(hw) = d.hwmon.clone() else { continue };
            if (d.media == "hdd" && !self.cfg.hdd_use_hwmon) || (!force && t.saturating_sub(d.last_hwmon) < self.cfg.temp_interval) {
                continue;
            }
            d.last_hwmon = t;
            if let Some(v) = crate::linux::read_hwmon(&hw) {
                if d.temp != Some(v) || d.standby {
                    self.dirty = true;
                }
                d.temp = Some(v);
                d.temp_source = Some("hwmon");
                d.temp_updated = Some(t);
                d.standby = false;
            }
        }
        self.take_temps();
        let (hdd_interval, temp_interval) = (self.cfg.hdd_temp_interval, SMART_TEMP_INTERVAL);
        let mut due: Vec<(String, Option<String>, bool)> = self.disks.values()
            // until the first SMART read is done (it brings the temperature too) a disk
            // may still need its -d type probed: a plain read could take long
            .filter(|d| d.smart_updated.is_some() && !d.scanning && !self.temp_jobs.contains_key(&d.path) && !d.external && !d.volume && !self.erasing(&d.key))
            .filter(|d| !(d.temp_source == Some("hwmon") && d.temp_updated.is_some_and(|u| t.saturating_sub(u) < 60)))
            .filter(|d| {
                let interval = if self.benchmarking(&d.key) { BENCH_TEMP_INTERVAL } else if d.media == "hdd" { hdd_interval } else { temp_interval };
                force || t.saturating_sub(d.last_temp_read) >= interval
            })
            .map(|d| (d.path.clone(), d.dev_type.clone(), self.benchmarking(&d.key)))
            .collect();
        due.sort_by_key(|x| !x.2);
        // one worker per disk: a disk that takes long to answer holds up neither the others
        // nor the main loop (requests, the live numbers of a benchmark, the state file)
        for (path, dev_type, bench) in due {
            if self.temp_jobs.len() >= PARALLEL_TEMPS && !bench {
                break;
            }
            #[cfg(windows)]
            let native = self.disks.get(&path).filter(|d| d.native).map(|d| self.windows_info(d)["number"].as_i64());
            #[cfg(not(windows))]
            let native: Option<Option<i64>> = None;
            let (sc, dev) = (self.smartctl.clone(), path.clone());
            self.temp_jobs.insert(path, thread::spawn(move || match native {
                #[cfg(windows)]
                Some(n) => n.and_then(|n| crate::windisk::nvme_read(n, &dev)).map(|r| r.0).unwrap_or(Value::Null),
                #[cfg(not(windows))]
                Some(_) => Value::Null,
                None => sc.run(&["-A", "-n", "standby"], dev_type.as_deref(), crate::raid::smart_dev(&dev), 30).1,
            }));
        }
    }

    /// Stores the temperatures that the workers of temp_tick have read by now.
    fn take_temps(&mut self) {
        let done: Vec<String> = self.temp_jobs.iter().filter(|(_, h)| h.is_finished()).map(|(p, _)| p.clone()).collect();
        for path in done {
            let Some(js) = self.temp_jobs.remove(&path).and_then(|h| h.join().ok()) else { continue };
            let standby = is_standby(&messages(&js));
            let temp = temp_from(&js);
            let Some(d) = self.disks.get_mut(&path) else { continue };
            d.last_temp_read = now();
            if standby {
                if !d.standby || d.temp.is_some() {
                    self.dirty = true;
                }
                d.standby = true;
                d.temp = None;
            } else if let Some(v) = temp {
                if d.temp != Some(v) || d.standby {
                    self.dirty = true;
                }
                d.temp = Some(v);
                d.temp_source = Some("smart");
                d.temp_updated = Some(d.last_temp_read);
                d.standby = false;
            }
        }
    }

    fn sample_history(&mut self) {
        let t = now();
        for d in self.disks.values() {
            if let (Some(v), Some(up)) = (d.temp, d.temp_updated) {
                if t.saturating_sub(up) < 180 {
                    self.history.add(&d.key, t, v);
                }
            }
        }
        self.sample_usage();
    }

    /// Drives that keep no usage counters of their own (no SMART: USB flash drives, SD
    /// cards): count what the OS sees them read and write, and how often they are plugged in.
    fn sample_usage(&mut self) {
        let mut seen = HashSet::new();
        let mut notes = Vec::new();
        for d in self.disks.values() {
            if d.raw.as_ref().is_some_and(|js| poh_written(js).1.is_some()) || d.key == d.path || d.member.is_some() {
                continue;
            }
            #[cfg(windows)]
            let counters = self.windows_info(d)["number"].as_u64()
                .and_then(|n| crate::windisk::io_counters(n as u32)).map(|c| (c.0, c.1));
            #[cfg(target_os = "linux")]
            let counters = crate::linux::io_bytes(d.path.trim_start_matches("/dev/"));
            #[cfg(not(any(windows, target_os = "linux")))]
            let counters: Option<(u64, u64)> = None;
            notes.push((d.key.clone(), counters, !self.present.contains(&d.key)));
            seen.insert(d.key.clone());
        }
        for (key, counters, connected) in notes {
            self.history.note_usage(&key, counters, connected);
        }
        self.present = seen;
    }

    /// Windows: a drive whose SMART read gave no serial number (most USB flash drives)
    /// is known by the serial number Windows reports, not by its /dev/sdX name, which
    /// another drive gets after a re-plug.
    fn fix_keys(&mut self) {
        if !cfg!(windows) {
            return;
        }
        let fixes: Vec<(String, String)> = self.disks.values()
            .filter(|d| d.key == d.path)
            .filter_map(|d| {
                let w = self.windows_info(d);
                if !(w["removable"] == true || matches!(w["bus_type"].as_str(), Some("USB" | "SD" | "MMC"))) {
                    return None;
                }
                let serial = norm_serial(w["serial"].as_str().unwrap_or(""));
                (serial.len() >= 4 && !serial.bytes().all(|b| b == b'0')).then(|| (d.path.clone(), serial))
            })
            .collect();
        for (path, serial) in fixes {
            if self.disks.values().any(|d| d.key == serial) {
                continue;
            }
            if let Some(d) = self.disks.get_mut(&path) {
                let old = std::mem::replace(&mut d.key, serial.clone());
                self.dirty = true;
                self.move_tests(&old, &serial);
            }
        }
    }

    // ---------------------------------------------------------- requests

    fn process_requests(&mut self) {
        let Ok(rd) = fs::read_dir(paths::requests_dir()) else { return };
        let files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).take(32).collect();
        for p in files {
            if let Some(req) = take_request(&p) {
                self.handle_request(&req);
            }
        }
        // tests that write to a drive: only from an administrator (see authorize)
        let Ok(rd) = fs::read_dir(paths::authorized_dir()) else { return };
        for p in rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).take(32).collect::<Vec<_>>() {
            let trusted = paths::owned_by_admin(&p);
            let Some(req) = take_request(&p) else { continue };
            if trusted {
                self.surface_request(&req, true);
            } else {
                log("a write test request that does not come from an administrator was ignored");
            }
        }
    }

    /// {"action": "surface", "mode", "disks": [{"key", "size"}], "options": {..}}. Without
    /// `admin` only the read test runs: every local user can write to the requests folder.
    fn surface_request(&mut self, req: &Value, admin: bool) {
        if req["action"] != "surface" {
            return;
        }
        let name = req["mode"].as_str().unwrap_or("");
        if name == "secure_erase" {
            // one drive per request, and only with an administrator's approval
            match (admin, req["disks"].as_array().map(Vec::as_slice)) {
                (true, Some([d])) => self.start_erase(d["key"].as_str().unwrap_or(""), d["size"].as_u64(), req["options"]["method"].as_str().unwrap_or("")),
                _ => log("secure erase refused: needs an administrator and exactly one drive"),
            }
            return;
        }
        if name == "unlock" {
            match (admin, req["disks"].as_array().map(Vec::as_slice)) {
                (true, Some([d])) => self.start_unlock(d["key"].as_str().unwrap_or(""), d["size"].as_u64(), &req["options"]),
                _ => log("unlocking refused: needs an administrator and exactly one drive"),
            }
            return;
        }
        for d in req["disks"].as_array().into_iter().flatten().take(64) {
            let (Some(key), Some(size)) = (d["key"].as_str(), d["size"].as_u64()) else { continue };
            // repair = read everything, then repair what was found
            let mode = if name == "repair" { Some(crate::surface::Mode::Read) } else { crate::surface::Mode::parse(name) };
            let fix = name == "repair";
            match mode {
                Some(m) if !admin && (m.writes() || fix) => log(&format!("{name} test on {key} refused: needs an administrator")),
                Some(m) => self.start_surface(key, Some(size), m, &req["options"], fix),
                None if name == "quickfix" && admin => self.start_quick_fix(key, Some(size)),
                None => log(&format!("unknown test: {name}")),
            }
        }
    }

    fn handle_request(&mut self, req: &Value) {
        let action = req.get("action").and_then(Value::as_str).unwrap_or("");
        let t = now();
        match action {
            "refresh" => {
                if t.saturating_sub(self.last_refresh) < 15 {
                    return;
                }
                self.last_refresh = t;
                self.raid_last = 0;
                for d in self.disks.values_mut() {
                    d.next_scan = 0;
                    self.wake.insert(d.path.clone());
                }
                self.temp_tick(true);
            }
            "readtest" => self.start_surface(req.get("disk").and_then(Value::as_str).unwrap_or(""), None, crate::surface::Mode::Read, &Value::Null, false),
            "surface" => self.surface_request(req, false),
            "flashtest" => {
                let kind = match req.get("type").and_then(Value::as_str) {
                    Some("quick") => "quick",
                    Some("capacity") => "capacity",
                    Some("speed") => "speed",
                    Some("fix") => "fix",
                    _ => return,
                };
                self.start_flash_test(req.get("disk").and_then(Value::as_str).unwrap_or(""), kind);
            }
            "bench" => {
                let kind = if req["type"] == "sustain" { "sustain" } else { "bench" };
                self.start_bench(req["disk"].as_str().unwrap_or(""), kind, req["runs"].as_u64().unwrap_or(3).clamp(1, 5));
            }
            "flashtest_abort" => {
                // a secure erase cannot be stopped: the drive goes on by itself
                if let Some((_, _, stop)) = self.jobs.get(req.get("disk").and_then(Value::as_str).unwrap_or("")).filter(|j| !matches!(j.0, "erase" | "unlock")) {
                    stop.store(true, Ordering::SeqCst);
                }
            }
            "readtest_abort" => {
                if let Some((_, stop)) = self.read_tests.get(req.get("disk").and_then(Value::as_str).unwrap_or("")) {
                    stop.store(true, Ordering::SeqCst);
                }
            }
            "selftest" | "abort" => {
                let key = req.get("disk").and_then(Value::as_str).unwrap_or("");
                let ttype = req.get("type").and_then(Value::as_str).unwrap_or("");
                if action == "selftest" && ttype != "short" && ttype != "long" {
                    return;
                }
                let Some(d) = self.disks.values().find(|d| d.key == key) else { return };
                if t.saturating_sub(d.last_test_request) < 20 || d.external || d.volume || self.erasing(key) {
                    return; // ssacli cannot start a self-test; a logical drive has none
                }
                let (path, dev_type) = (d.path.clone(), d.dev_type.clone());
                let args: Vec<&str> = if action == "abort" { vec!["-X"] } else { vec!["-t", ttype] };
                let (rc, js) = self.smartctl.run(&args, dev_type.as_deref(), crate::raid::smart_dev(&path), 60);
                let ok = rc >= 0 && rc & 0x6 == 0;
                let msg = short(&messages(&js), 300);
                log(&format!("self-test {action} {ttype} on {path} -> rc={rc}"));
                if let Some(d) = self.disks.get_mut(&path) {
                    d.last_test_request = t;
                    d.last_request = Some(json!({
                        "action": action, "type": if ttype.is_empty() { Value::Null } else { json!(ttype) },
                        "ok": ok, "message": if msg.is_empty() { Value::Null } else { json!(msg) }, "at": t,
                    }));
                    d.next_scan = t + 5;
                }
                self.dirty = true;
            }
            _ => {}
        }
    }

    // ---------------------------------------------------------- read test

    /// A read test or flash test is running on this disk (one at a time: they would
    /// slow each other down and spoil the speeds).
    fn test_running(&self, key: &str) -> bool {
        self.read_tests.get(key).is_some_and(|(st, _)| st.lock().unwrap()["running"] == true)
            || self.jobs.get(key).is_some_and(|(_, st, _)| st.lock().unwrap()["running"] == true)
    }

    /// The disk a write test was asked for: exactly one device has this key and it still
    /// has the size the user saw (cheap USB sticks share serial numbers).
    /// `wipe`: everything on it is going to be deleted.
    fn write_target(&self, key: &str, size: Option<u64>, what: Change) -> Result<(String, Option<u32>, u64), &'static str> {
        let mut found: Option<(String, Option<u32>, u64)> = None;
        for d in self.disks.values().filter(|d| d.key == key) {
            let blocked = match what {
                Change::Repair => self.repair_blocked(d),
                Change::Wipe => self.wipe_blocked(d),
                Change::Unlock => self.unlock_blocked(d),
            };
            if let Some(why) = blocked {
                return Err(why);
            }
            let (dev, total) = self.read_test_target(d).ok_or("unsupported")?;
            let n = self.windows_info(d)["number"].as_u64().and_then(|n| u32::try_from(n).ok());
            if cfg!(windows) && n.is_none() {
                return Err("unsupported");
            }
            // the same disk can be listed twice (/dev/sda and /dev/csmi0,0)
            if found.as_ref().is_some_and(|f| f.0 != dev) {
                return Err("two disks with this serial number");
            }
            found = Some((dev, n, total));
        }
        let f = found.ok_or("not found")?;
        #[cfg(windows)]
        if what != Change::Repair && f.1.is_some_and(crate::windisk::pooled) {
            return Err("part of a storage pool or dynamic disk");
        }
        if size.is_some_and(|s| s != f.2) {
            return Err("another disk than the one chosen");
        }
        Ok(f)
    }

    /// The service ends: a test must not be cut off in the middle of a block.
    fn stop_tests(&mut self) {
        let all: Vec<_> = self.read_tests.values().map(|(st, stop)| (st.clone(), stop.clone()))
            .chain(self.jobs.values().map(|(_, st, stop)| (st.clone(), stop.clone()))).collect();
        for (_, stop) in &all {
            stop.store(true, Ordering::SeqCst);
        }
        let end = Instant::now() + Duration::from_secs(20);
        while Instant::now() < end && all.iter().any(|(st, _)| st.lock().unwrap()["running"] == true) {
            thread::sleep(Duration::from_millis(50));
        }
        self.sync_read_tests();
    }

    /// Surface test of the whole disk or a part of it (surface.rs). With `fix` a quick
    /// fix follows when a read test found bad sectors.
    fn start_surface(&mut self, key: &str, size: Option<u64>, mode: crate::surface::Mode, options: &Value, fix: bool) {
        if self.test_running(key) {
            return;
        }
        let Some(d) = self.disks.values().find(|d| d.key == key) else { return };
        let target = if password_locked(d.raw.as_ref()) {
            Err("password") // every block would be called bad
        } else if mode.writes() || fix {
            self.write_target(key, size, if mode.destroys() { Change::Wipe } else { Change::Repair })
        } else {
            self.read_test_target(d).map(|(dev, total)| (dev, None, total)).ok_or("no readable device")
        };
        let (dev, disk, total) = match target {
            Ok(t) => t,
            Err(why) => return log(&format!("{} test refused on {key}: {why}", mode.name())),
        };
        let usb = d.block["tran"] == "usb" || matches!(self.windows_info(d)["bus_type"].as_str(), Some("USB" | "SD" | "MMC"));
        let workers = crate::surface::workers_for(d.media, usb);
        let o = crate::surface::Options::parse(options, total);
        let st = Arc::new(Mutex::new(json!({
            "running": true, "started": now(), "total": total, "from": o.from, "to": o.to, "done": 0, "progress": 0.0,
            "errors": 0, "bad_bytes": 0, "avg_mbps": null, "min_mbps": null, "map": [], "slow": 0,
            "mode": mode.name(), "fix": fix, "order": options["order"], "pattern": options["pattern"],
        })));
        let stop = Arc::new(AtomicBool::new(false));
        log(&format!("{} test started on {dev} ({key})", mode.name()));
        {
            let (st, stop) = (st.clone(), stop.clone());
            thread::spawn(move || crate::surface::surface_test(&dev, disk, total, mode, &o, workers, &st, &stop));
        }
        self.read_tests.insert(key.to_string(), (st, stop));
        self.dirty = true;
    }

    /// Why bad sectors of this disk cannot be repaired, or None.
    fn repair_blocked(&self, d: &Disk) -> Option<&'static str> {
        self.system_blocked(d).or_else(|| {
            if self.read_test_target(d).is_none() {
                return Some("unsupported"); // its size is not known
            }
            if password_locked(d.raw.as_ref()) {
                return Some("password");
            }
            let ro = if cfg!(windows) { self.windows_info(d)["writable"] == false } else { d.block["ro"] == true };
            ro.then_some("readonly")
        })
    }

    /// Why nothing at all may be written to this disk, or None.
    fn system_blocked(&self, d: &Disk) -> Option<&'static str> {
        if d.member.is_some() || d.volume || d.synthetic {
            return Some("raid"); // the controller does it, from its copy of the data
        }
        if !cfg!(any(windows, target_os = "linux")) || self.read_test_target(d).is_none() {
            return Some("unsupported");
        }
        if cfg!(windows) {
            let w = self.windows_info(d);
            // Windows cannot take its own volume offline
            let sys = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()).to_uppercase();
            if w["volumes"].as_array().into_iter().flatten().any(|v| v["letter"].as_str().is_some_and(|l| l.to_uppercase() == sys)) {
                return Some("system");
            }
            return None;
        }
        // other mounted volumes: the repair reports "busy" (O_EXCL)
        let system = d.filesystems.as_array().into_iter().flatten()
            .flat_map(|f| f["mounts"].as_array().into_iter().flatten().filter_map(Value::as_str))
            .any(|m| matches!(m, "/" | "/boot" | "/boot/efi" | "/efi" | "/usr" | "/var" | "/home"));
        system.then_some("system")
    }

    /// Why this disk must not be emptied, or None: also a disk that only holds the boot
    /// partition (often without a drive letter) is needed to start the computer.
    fn wipe_blocked(&self, d: &Disk) -> Option<&'static str> {
        self.repair_blocked(d).or_else(|| self.boot_blocked(d))
    }

    /// The same, for a disk that is write-protected or locked itself.
    fn unlock_blocked(&self, d: &Disk) -> Option<&'static str> {
        self.system_blocked(d).or_else(|| self.boot_blocked(d))
    }

    fn boot_blocked(&self, d: &Disk) -> Option<&'static str> {
        #[cfg(windows)]
        {
            let n = self.windows_info(d)["number"].as_u64().and_then(|n| u32::try_from(n).ok());
            let Some(n) = n else { return Some("unsupported") };
            if crate::windisk::boot_disks().map_or(true, |b| b.contains(&n)) {
                return Some("boot");
            }
        }
        #[cfg(target_os = "linux")]
        if crate::linux::boot_disk(&d.path) {
            return Some("boot");
        }
        None
    }

    /// Whether the drive can erase itself, and how: {blocked, methods, size}. Null for
    /// drives that are not NVMe SSDs of this computer.
    fn erase_info(&self, d: &Disk) -> Value {
        // a USB case or a RAID driver does not pass the commands on (or worse)
        let nvme = if cfg!(windows) {
            self.windows_info(d)["bus_type"] == "NVMe"
        } else {
            #[cfg(target_os = "linux")]
            { crate::linux::pcie_nvme(&d.path) }
            #[cfg(not(target_os = "linux"))]
            { false }
        };
        if !nvme || d.member.is_some() || d.volume || d.synthetic {
            return Value::Null;
        }
        let ctrl = d.identify.as_ref().and_then(|i| i["ctrl"].as_str()).map(crate::erase::from_hex).unwrap_or_default();
        let methods: Vec<&str> = crate::erase::methods(&ctrl).into_iter().map(crate::erase::Method::name).collect();
        let blocked = self.wipe_blocked(d)
            .or(if crate::erase::system_too_old() { Some("windows") } else if methods.is_empty() { Some("unsupported") } else { None });
        json!({"blocked": blocked, "methods": methods, "size": self.read_test_target(d).map(|t| t.1)})
    }

    /// Secure erase (erase.rs): the drive deletes everything it holds.
    fn start_erase(&mut self, key: &str, size: Option<u64>, method: &str) {
        if self.test_running(key) {
            return log(&format!("secure erase refused on {key}: a test is running"));
        }
        let Some(d) = self.disks.values().find(|d| d.key == key) else { return log("secure erase refused: no such drive") };
        let info = self.erase_info(d);
        let method = crate::erase::Method::parse(method).filter(|m| info["methods"].as_array().is_some_and(|l| l.iter().any(|x| x == m.name())));
        let (Some(method), Some(_), false, true) = (method, size, info.is_null(), info["blocked"].is_null()) else {
            return log(&format!("secure erase refused on {key}: {}", info["blocked"]));
        };
        let (dev, disk, total) = match self.write_target(key, size, Change::Wipe) {
            Ok(t) => t,
            Err(why) => return log(&format!("secure erase refused on {key}: {why}")),
        };
        let serial = d.raw.as_ref().and_then(|r| r["serial_number"].as_str()).unwrap_or("").to_string();
        let st = Arc::new(Mutex::new(json!({
            "running": true, "started": now(), "progress": 0.0, "type": "erase", "method": method.name(), "total": total,
        })));
        let stop = Arc::new(AtomicBool::new(false));
        log(&format!("secure erase ({}) started on {dev} ({key})", method.name()));
        {
            let (st, stop) = (st.clone(), stop.clone());
            thread::spawn(move || crate::erase::secure_erase(&dev, disk, total, &serial, method, &st, &stop));
        }
        self.jobs.insert(key.to_string(), ("erase", st, stop));
        self.dirty = true;
    }

    /// The locks found on the drive (unlock.rs): {locks, blocked, size, fs, tcg}. Null
    /// where the app could not remove any.
    fn lock_info(&self, d: &Disk) -> Value {
        if !cfg!(any(windows, target_os = "linux")) || d.member.is_some() || d.volume || d.synthetic {
            return Value::Null;
        }
        let Some((_, size)) = self.read_test_target(d) else { return Value::Null };
        let w = self.windows_info(d);
        let tcg = d.tcg.clone().unwrap_or(Value::Null);
        let readonly = if cfg!(windows) { w["writable"] == false } else { d.block["ro"] == true };
        let bitlocker = w["volumes"].as_array().into_iter().flatten().any(|v| v["locked"] == true)
            || d.filesystems.as_array().into_iter().flatten().any(|f| f["fstype"] == "BitLocker");
        let locks: Vec<&str> = [("psid", tcg["enabled"] == true && tcg["psid"] == true), ("readonly", readonly), ("bitlocker", bitlocker)]
            .into_iter().filter(|l| l.1).map(|l| l.0).collect();
        json!({
            "locks": locks, "blocked": if locks.is_empty() { None } else { self.unlock_blocked(d) }, "size": size, "fs": crate::unlock::file_systems(),
            "tcg": tcg,
        })
    }

    /// Remove a lock, and with keep = false format the drive (unlock.rs).
    fn start_unlock(&mut self, key: &str, size: Option<u64>, o: &Value) {
        if self.test_running(key) {
            return log(&format!("unlocking refused on {key}: a test is running"));
        }
        let Some(d) = self.disks.values().find(|d| d.key == key) else { return log("unlocking refused: no such drive") };
        let info = self.lock_info(d);
        let lock = crate::unlock::Lock::parse(o["lock"].as_str().unwrap_or("")).filter(|l| info["locks"].as_array().is_some_and(|a| a.iter().any(|x| x == l.name())));
        let (Some(lock), Some(_)) = (lock, size) else { return log(&format!("unlocking refused on {key}: no such lock")) };
        let (dev, disk, total) = match self.write_target(key, size, Change::Unlock) {
            Ok(t) => t,
            Err(why) => return log(&format!("unlocking refused on {key}: {why}")),
        };
        let removable = if cfg!(windows) { self.windows_info(d)["removable"] == true } else { d.block["removable"] == true || d.path.contains("mmcblk") };
        let job = crate::unlock::Job {
            dev, disk, total, lock, removable,
            keep: o["keep"] != false, // deleting has to be asked for
            secret: o["secret"].as_str().unwrap_or("").to_string(),
            fs: o["fs"].as_str().unwrap_or("").to_string(),
        };
        let st = Arc::new(Mutex::new(json!({"running": true, "started": now(), "type": "unlock", "lock": lock.name(), "keep": job.keep, "total": total})));
        log(&format!("unlocking ({}, {}) started on {} ({key})", lock.name(), if job.keep { "keep the data" } else { "format" }, job.dev));
        {
            let st = st.clone();
            thread::spawn(move || crate::unlock::unlock(&job, &st));
        }
        self.jobs.insert(key.to_string(), ("unlock", st, Arc::new(AtomicBool::new(false))));
        self.dirty = true;
    }

    /// The drive is erasing itself: leave it alone.
    fn erasing(&self, key: &str) -> bool {
        self.jobs.get(key).is_some_and(|(kind, st, _)| matches!(*kind, "erase" | "unlock") && st.lock().unwrap()["running"] == true)
    }

    /// The places known to be bad: areas of the last read test, and what the SMART logs name.
    fn repair_targets(&self, d: &Disk) -> crate::surface::Targets {
        let total = self.read_test_target(d).map_or(0, |t| t.1);
        let rt = self.read_test_state(&d.key);
        // another size: another drive with the same serial number (cheap USB sticks)
        let same = rt["running"] != true && rt["total"].as_u64() == Some(total);
        let last = &self.history.tests.get(&d.key).map(|t| t["quickfix"].clone()).unwrap_or(Value::Null);
        let since = last["poh"].as_u64().filter(|_| matches!(last["verdict"].as_str(), Some("fixed" | "clean")));
        crate::surface::Targets {
            bad: if same { crate::surface::ranges_of(&rt["bad"]) } else { Vec::new() },
            near: d.raw.as_ref().map(|r| crate::surface::smart_places(r, total, since)).unwrap_or_default(),
        }
    }

    fn repair_info(&self, d: &Disk) -> Value {
        let t = self.repair_targets(d);
        json!({"blocked": self.repair_blocked(d), "wipe_blocked": self.wipe_blocked(d), "size": self.read_test_target(d).map(|t| t.1), "areas": t.bad.len(), "smart": t.near.len()})
    }

    /// Repair the known bad places. Every one is read again first; see surface.rs for
    /// what may be written.
    fn start_quick_fix(&mut self, key: &str, size: Option<u64>) {
        if self.test_running(key) {
            return;
        }
        let Some(d) = self.disks.values().find(|d| d.key == key) else { return };
        let (dev, disk, total) = match self.write_target(key, size, Change::Repair) {
            Ok(t) => t,
            Err(why) => return log(&format!("quick fix refused on {key}: {why}")),
        };
        let targets = self.repair_targets(d);
        if targets.bad.is_empty() && targets.near.is_empty() {
            log(&format!("quick fix on {key}: no known bad places"));
            return;
        }
        let poh = d.raw.as_ref().and_then(|r| poh_written(r).0);
        let st = Arc::new(Mutex::new(json!({
            "running": true, "started": now(), "progress": 0.0, "type": "quickfix", "total": total, "poh": poh,
        })));
        let stop = Arc::new(AtomicBool::new(false));
        log(&format!("quick fix started on {dev} ({key}): {} areas, {} places from SMART", targets.bad.len(), targets.near.len()));
        {
            let (st, stop) = (st.clone(), stop.clone());
            thread::spawn(move || crate::surface::quick_fix(&dev, disk, total, &targets, &st, &stop));
        }
        self.jobs.insert(key.to_string(), ("quickfix", st, stop));
        self.dirty = true;
    }

    /// Progress goes out with every state write; finished results go to the history.
    fn sync_read_tests(&mut self) {
        let mut done = false;
        let mut to_fix: Vec<String> = Vec::new();
        let mut fixed: Vec<(String, Value)> = Vec::new();
        let mut rescan: Vec<String> = Vec::new();
        for (key, (st, _)) in &self.read_tests {
            let mut v = st.lock().unwrap();
            if v["running"] == true {
                self.dirty = true;
            } else if v["saved"] != true {
                v["saved"] = json!(true);
                let mut result = v.clone();
                if let Some(o) = result.as_object_mut() {
                    o.remove("saved");
                }
                if result["aborted"] != true && result["error"].is_null() {
                    self.history.log_test(key, json!({
                        // the speeds of other modes are not comparable with a read test
                        "type": if result["mode"] == "read" { "read" } else { "surface" }, "mode": result["mode"], "at": result["finished"], "avg": result["avg_mbps"], "min": result["min_mbps"],
                        "slow": result["slow"], "errors": result["errors"],
                    }));
                    if result["fix"] == true && result["errors"].as_u64().unwrap_or(0) > 0 {
                        to_fix.push(key.clone());
                    }
                }
                self.history.read_tests.insert(key.clone(), result);
                self.history.dirty = true;
                self.dirty = true;
                done = true;
                // rewritten sectors change the pending / reallocated counters
                if v["mode"] != "read" {
                    if let Some(d) = self.disks.values_mut().find(|d| d.key == *key) {
                        d.next_scan = 0;
                    }
                }
            }
        }
        for (key, (kind, st, _)) in &self.jobs {
            let mut v = st.lock().unwrap();
            if v["running"] == true {
                self.dirty = true;
                if let (true, Some(temp)) = (matches!(*kind, "bench" | "sustain"), self.disks.values().find(|d| d.key == *key).and_then(|d| d.temp)) {
                    if v["temp_start"].is_null() {
                        v["temp_start"] = json!(temp);
                    }
                    v["temp_max"] = json!(v["temp_max"].as_i64().unwrap_or(temp).max(temp));
                }
                continue;
            }
            if v["saved"] == true {
                continue;
            }
            v["saved"] = json!(true);
            let mut result = v.clone();
            if let Some(o) = result.as_object_mut() {
                o.remove("saved");
            }
            log(&format!("{kind} test {key}: verdict={} aborted={} error={}",
                result["verdict"], result["aborted"], result["error"]));
            if result["aborted"] != true && result["error"].is_null() {
                let summary = match *kind {
                    "quick" => json!({"verdict": result["verdict"], "wrap_at": result["wrap_at"], "failed": result["failed"],
                        "real": result["real_bytes"], "probe": result["probe"]}),
                    "fix" => json!({"verdict": result["verdict"], "size": result["size"], "fs": result["fs"]}),
                    "quickfix" => json!({"verdict": result["verdict"], "blocks": result["blocks"], "recovered": result["recovered"],
                        "zeroed": result["zeroed"], "failed": result["failed"], "remaining_bytes": result["remaining_bytes"]}),
                    "erase" => json!({"verdict": result["verdict"], "method": result["method"], "checked": result["checked"]}),
                    "unlock" => json!({"verdict": result["verdict"], "lock": result["lock"], "fs": result["fs"], "format_error": result["format_error"]}),
                    "bench" => {
                        let pair = |id: &str| json!([result["results"][id]["read"]["mbps"], result["results"][id]["write"]["mbps"]]);
                        json!({"runs": result["runs"], "seq_q8": pair("seq_q8"), "seq_q1": pair("seq_q1"),
                            "rnd_q32": pair("rnd_q32"), "rnd_q1": pair("rnd_q1"), "temp": result["temp_max"]})
                    }
                    "sustain" => json!({"fast": result["fast"], "steady": result["steady"], "cache": result["cache_bytes"],
                        "written": result["written"], "temp": result["temp_max"]}),
                    "capacity" => json!({"verdict": result["verdict"], "bad": result["bad"], "written": result["written"],
                        "real": result["real_estimate"], "write": result["write_mbps"], "read": result["read_mbps"],
                        "steady": result["steady_mbps"], "cache": result["cache_bytes"]}),
                    _ => json!({"write": result["seq_write"], "read": result["seq_read"],
                        "iops_read": result["iops_read"], "iops_write": result["iops_write"]}),
                };
                let mut entry = json!({"type": kind, "at": result["finished"]});
                if let (Some(o), Value::Object(e)) = (entry.as_object_mut(), summary) {
                    o.extend(e);
                }
                self.history.log_test(key, entry);
            }
            if matches!(*kind, "erase" | "unlock") {
                rescan.push(key.clone());
            }
            if *kind == "quickfix" {
                fixed.push((key.clone(), result.clone()));
            }
            let e = self.history.tests.entry(key.clone()).or_insert_with(|| json!({}));
            if !e.is_object() {
                *e = json!({});
            }
            e[*kind] = result;
            self.history.dirty = true;
            self.dirty = true;
            done = true;
        }
        for key in rescan {
            for d in self.disks.values_mut().filter(|d| d.key == key) {
                d.next_scan = 0;
                d.tcg = None;
            }
        }
        for (key, fix) in fixed {
            if let Some((st, _)) = self.read_tests.get(&key) {
                crate::surface::apply_fix(&mut st.lock().unwrap(), &fix);
            }
            if let Some(rt) = self.history.read_tests.get_mut(&key) {
                crate::surface::apply_fix(rt, &fix);
            }
            // the pending / reallocated sector counters changed
            if let Some(d) = self.disks.values_mut().find(|d| d.key == key) {
                d.next_scan = 0;
            }
        }
        for key in to_fix {
            self.start_quick_fix(&key, None);
        }
        // a test result can be hours of work: write it now, not at the next 10-minute save
        if done {
            self.history.save();
        }
    }

    /// The volume a capacity / speed test writes to: the one with the most free space
    /// on this disk, never the system drive. (root, free, size)
    fn test_volume(&self, d: &Disk) -> Option<(PathBuf, u64, u64)> {
        let mut best: Option<(PathBuf, u64, u64)> = None;
        let mut consider = |root: PathBuf, free: Option<u64>, size: Option<u64>| {
            if let (Some(free), Some(size)) = (free, size) {
                if best.as_ref().map_or(true, |b| free > b.1) {
                    best = Some((root, free, size));
                }
            }
        };
        if cfg!(windows) {
            let sys = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()).to_uppercase();
            for v in self.windows_info(d)["volumes"].as_array().into_iter().flatten() {
                let Some(letter) = v["letter"].as_str().filter(|l| l.to_uppercase() != sys) else { continue };
                consider(PathBuf::from(format!("{letter}\\")), v["free"].as_u64(), v["size"].as_u64());
            }
        } else {
            const SYSTEM: &[&str] = &["/", "/home", "/usr", "/var", "/opt", "/srv", "/tmp"];
            for (m, free, size) in self.unix_volumes(d) {
                if !SYSTEM.contains(&m.as_str()) {
                    consider(PathBuf::from(m), Some(free), Some(size));
                }
            }
        }
        best
    }

    /// Where the file systems of this disk are mounted. (folder, free, size)
    fn unix_volumes(&self, d: &Disk) -> Vec<(String, u64, u64)> {
        // systemd gives the service mounts of its own (/var/tmp, its data folder): the tests
        // run outside, so only the mounts of the whole system count
        let system = fs::read_to_string("/proc/1/mountinfo").map(|t| mount_points(&t)).unwrap_or_default();
        let mut out = Vec::new();
        for f in d.filesystems.as_array().into_iter().flatten() {
            let (Some(size), Some(used)) = (f["size"].as_u64(), f["used"].as_u64()) else { continue };
            for m in f["mounts"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                if m.starts_with('/') && !m.starts_with("/boot") && m != "/efi" && m != "/etc" && (system.is_empty() || system.contains(m)) {
                    out.push((m.to_string(), size.saturating_sub(used), size));
                }
            }
        }
        out
    }

    /// The volumes of this disk that a benchmark can use, the one with the most free space
    /// first; also the system drive, whose files it never touches. (root, free, size)
    fn bench_volumes(&self, d: &Disk) -> Vec<(String, u64, u64)> {
        let mut out: Vec<(String, u64, u64)> = Vec::new();
        if cfg!(windows) {
            for v in self.windows_info(d)["volumes"].as_array().into_iter().flatten() {
                if let (Some(l), Some(free), Some(size)) = (v["letter"].as_str(), v["free"].as_u64(), v["size"].as_u64()) {
                    out.push((format!("{l}\\"), free, size));
                }
            }
        } else if cfg!(target_os = "linux") {
            out = self.unix_volumes(d);
        }
        // the same file system in several places: the shortest path is the clearest
        out.sort_by_key(|v| (std::cmp::Reverse(v.1), v.0.len()));
        out
    }

    fn benchmarking(&self, key: &str) -> bool {
        self.jobs.get(key).is_some_and(|(kind, st, _)| matches!(*kind, "bench" | "sustain") && st.lock().unwrap()["running"] == true)
    }

    fn start_bench(&mut self, key: &str, kind: &'static str, runs: u64) {
        if self.test_running(key) {
            return;
        }
        let Some(d) = self.disks.values().find(|d| d.key == key) else { return };
        let volumes = self.bench_volumes(d);
        let max = volumes.first().map_or(0, |v| crate::bench::sustain_bytes(v.1, v.2));
        let mut state = json!({"running": true, "started": now(), "progress": 0.0, "type": kind});
        let stop = Arc::new(AtomicBool::new(false));
        let error = match volumes.first() {
            None => Some("no_volume"),
            Some(v) if v.1 < crate::bench::NEEDS_FREE || (kind == "sustain" && max == 0) => Some("not enough free space"),
            Some(_) => None,
        };
        if let Some(e) = error {
            log(&format!("{kind} on {key}: {e}"));
            state = json!({"running": false, "finished": now(), "type": kind, "error": e});
        }
        let st = Arc::new(Mutex::new(state));
        if error.is_none() {
            // the first one that takes a file is used (Linux: "/" can be read-only)
            let roots: Vec<&String> = volumes.iter().filter(|v| v.1 >= crate::bench::NEEDS_FREE).map(|v| &v.0).collect();
            let req = json!({"kind": kind, "roots": roots, "runs": runs, "secs": if runs == 1 { 2.0 } else { 3.0 }, "max": max});
            log(&format!("{kind} started on {key}: {req}"));
            let (st2, stop2) = (st.clone(), stop.clone());
            thread::spawn(move || crate::bench::spawn(&req, &st2, &stop2));
        }
        self.jobs.insert(key.to_string(), (kind, st, stop));
        self.dirty = true;
    }

    /// Start a flash test (`quick` = read only on the raw device, `capacity` / `speed`
    /// = write test files to a volume of the disk).
    fn start_flash_test(&mut self, key: &str, kind: &'static str) {
        if self.test_running(key) {
            return;
        }
        let Some(d) = self.disks.values().find(|d| d.key == key) else { return };
        let st = Arc::new(Mutex::new(json!({"running": true, "started": now(), "progress": 0.0, "type": kind})));
        let stop = Arc::new(AtomicBool::new(false));
        let (st2, stop2) = (st.clone(), stop.clone());
        if kind == "quick" {
            let Some((dev, total)) = self.read_test_target(d) else {
                log(&format!("quick check: no readable device for {key}"));
                return;
            };
            use crate::flashtest::Probe;
            let probe = match self.removable_target(d) {
                None => Probe::Skip("unsupported"),
                Some((_, false)) => Probe::Skip("readonly"),
                Some((disk, true)) if cfg!(any(windows, target_os = "linux")) => Probe::Run { disk },
                Some(_) => Probe::Skip("unsupported"),
            };
            log(&format!("quick check started on {dev} ({key})"));
            thread::spawn(move || crate::flashtest::quick_check(&dev, total, probe, &st2, &stop2));
        } else if kind == "fix" {
            // only a removable drive the write probe found fake, still the same size
            let last = self.history.tests.get(key).map(|t| t["quick"].clone()).unwrap_or(Value::Null);
            let target = self.read_test_target(d);
            let real = last["real_bytes"].as_u64().filter(|_| last["verdict"] == "fake");
            let ok = matches!(self.removable_target(d), Some((_, true)));
            let (Some((dev, total)), Some(real), true) = (target, real, ok) else {
                log(&format!("repair refused on {key}: not a fake removable drive"));
                return;
            };
            if last["total"].as_u64() != Some(total - total % 4096) {
                log(&format!("repair refused on {key}: the drive changed since the quick check"));
                return;
            }
            let disk = self.removable_target(d).and_then(|t| t.0);
            log(&format!("repair started on {dev} ({key}): {real} bytes"));
            thread::spawn(move || crate::flashtest::repair(&dev, disk, real, &st2));
        } else {
            let Some((root, free, size)) = self.test_volume(d) else {
                log(&format!("{kind} test: no volume to write to on {key}"));
                let mut v = st.lock().unwrap();
                v["running"] = json!(false);
                v["finished"] = json!(now());
                v["error"] = json!("no_volume");
                drop(v);
                self.jobs.insert(key.to_string(), (kind, st, stop));
                self.dirty = true;
                return;
            };
            log(&format!("{kind} test started on {} ({key})", root.display()));
            st.lock().unwrap()["volume"] = json!(root.to_string_lossy());
            let req = json!({"kind": kind, "root": root.to_string_lossy(), "free": free, "used": size.saturating_sub(free)});
            thread::spawn(move || crate::bench::spawn(&req, &st2, &stop2));
        }
        self.jobs.insert(key.to_string(), (kind, st, stop));
        self.dirty = true;
    }

    /// Last result of each flash test type, with the running one live.
    fn flash_tests_state(&self, key: &str) -> Value {
        let mut out = self.history.tests.get(key).cloned().filter(Value::is_object).unwrap_or_else(|| json!({}));
        if let Some((kind, st, _)) = self.jobs.get(key) {
            let mut v = st.lock().unwrap().clone();
            if let Some(o) = v.as_object_mut() {
                o.remove("saved");
            }
            out[*kind] = v;
        }
        out
    }

    /// A drive the write probe and the repair may write to: removable (USB, SD, MMC) and
    /// holding no system volume. (Windows disk number, writable) or None.
    fn removable_target(&self, d: &Disk) -> Option<(Option<u32>, bool)> {
        if cfg!(windows) {
            let w = self.windows_info(d);
            let removable = w["removable"] == true || matches!(w["bus_type"].as_str(), Some("USB" | "SD" | "MMC"));
            let sys = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()).to_uppercase();
            let system = w["volumes"].as_array().into_iter().flatten()
                .any(|v| v["letter"].as_str().is_some_and(|l| l.to_uppercase() == sys));
            let n = w["number"].as_u64().and_then(|n| u32::try_from(n).ok());
            return (removable && !system && n.is_some()).then(|| (n, w["writable"] != false));
        }
        let b = &d.block;
        let removable = b["tran"] == "usb" || b["removable"] == true || d.path.contains("mmcblk");
        const SYSTEM: &[&str] = &["/", "/boot", "/boot/efi", "/efi", "/home", "/usr", "/var", "/opt", "/srv", "/tmp"];
        let system = d.filesystems.as_array().into_iter().flatten()
            .flat_map(|f| f["mounts"].as_array().into_iter().flatten().filter_map(Value::as_str))
            .any(|m| SYSTEM.contains(&m));
        (removable && !system).then(|| (None, b["ro"] != true))
    }

    /// Device to read and its size: \\.\PhysicalDriveN on Windows, /dev/sdX on Linux.
    fn read_test_target(&self, d: &Disk) -> Option<(String, u64)> {
        if d.member.is_some() {
            return None; // the OS cannot read a disk behind a RAID controller (its logical drive can be)
        }
        if cfg!(windows) {
            let info = self.windows_info(d);
            return Some((format!(r"\\.\PhysicalDrive{}", info["number"].as_i64()?), info["size"].as_u64()?));
        }
        if cfg!(target_os = "linux") {
            let size = d.block["size"].as_u64()
                .or_else(|| d.raw.as_ref()?.pointer("/user_capacity/bytes")?.as_u64())?;
            return Some((d.path.clone(), size));
        }
        None
    }

    fn read_test_state(&self, key: &str) -> Value {
        if let Some((st, _)) = self.read_tests.get(key) {
            let mut v = st.lock().unwrap().clone();
            if let Some(o) = v.as_object_mut() {
                o.remove("saved");
            }
            return v;
        }
        self.history.read_tests.get(key).cloned().unwrap_or(Value::Null)
    }

    // ---------------------------------------------------------- state

    /// The Windows disk (number, drive letters) behind a smartctl device: serial first
    /// (SATA), then /dev/sdX = PhysicalDriveN, then capacity (NVMe serials differ).
    fn windows_info(&self, d: &Disk) -> Value {
        if d.member.is_some() {
            return Value::Null; // behind a RAID controller: not a Windows disk (a size match would be wrong)
        }
        let raw = d.raw.as_ref();
        let serial = raw.and_then(|j| j.get("serial_number")).and_then(Value::as_str).map(norm_serial).unwrap_or_default();
        let cap = raw.and_then(|j| j.pointer("/user_capacity/bytes").or_else(|| j.get("nvme_total_capacity"))).and_then(Value::as_u64);
        let w = &self.win_disks;
        let found = (!serial.is_empty())
            .then(|| w.iter().find(|x| x["serial"].as_str().map(norm_serial).as_deref() == Some(serial.as_str())))
            .flatten()
            .or_else(|| sd_index(&d.path).and_then(|i| w.iter().find(|x| x["number"].as_i64() == Some(i))))
            .or_else(|| cap.and_then(|c| {
                let same: Vec<&Value> = w.iter().filter(|x| x["size"].as_u64() == Some(c)).collect();
                (same.len() == 1).then(|| same[0])
            }));
        match found {
            Some(x) => json!({
                "number": x["number"], "model": x["model"], "size": x["size"], "bus_type": x["bus_type"],
                "health": x["health"], "status": x["status"], "events": x["events"], "volumes": x["volumes"],
                "serial": x["serial"], "media": x["media"], "removable": x["removable"], "writable": x["writable"],
                "hw": self.win_hw.iter().find(|h| h["number"] == x["number"]).cloned().unwrap_or(Value::Null),
            }),
            None => Value::Null,
        }
    }

    pub fn build_state(&self) -> Value {
        let mut list: Vec<&Disk> = self.disks.values().collect();
        list.sort_by_key(|d| (d.kind != "nvme", d.path.clone()));
        let mut seen = HashSet::new();
        let disks: Vec<Value> = list.into_iter()
            .filter(|d| seen.insert(d.key.clone())) // the same disk can be listed twice (e.g. /dev/sda and /dev/csmi0,0)
            .map(|d| {
                let (min, max) = self.history.minmax(&d.key);
                let (poh, written) = d.raw.as_ref().map(poh_written).unwrap_or((None, None));
                let mut disk = json!({
                    "name": d.path.trim_start_matches("/dev/"),
                    "path": d.path,
                    "dev_type": d.dev_type,
                    "key": d.key,
                    "kind": d.kind,
                    "media": d.media,
                    "smart_updated": d.smart_updated,
                    "smart_checked": d.smart_checked,
                    "smart": {"error": d.error, "error_detail": d.error_detail, "standby": d.standby, "scanning": d.scanning},
                    "temperature": {
                        "current": d.temp, "source": d.temp_source, "updated": d.temp_updated, "standby": d.standby,
                        "history": self.history.series(&d.key), "min_24h": min, "max_24h": max,
                    },
                    "last_request": d.last_request,
                    "windows": self.windows_info(d),
                    "read_test": self.read_test_state(&d.key),
                    "raw": d.raw,
                    "identify": d.identify,
                    "read_test_supported": self.read_test_target(d).is_some(),
                    "repair": self.repair_info(d),
                    "erase": self.erase_info(d),
                    "lock": self.lock_info(d),
                    "usage": self.history.usage(&d.key, poh, written),
                    "flash_tests": self.flash_tests_state(&d.key),
                    "test_log": self.history.test_log.get(&d.key).cloned().unwrap_or(json!([])),
                    "test_volume": self.test_volume(d).map(|v| json!({"root": v.0.to_string_lossy(), "free": v.1, "size": v.2})),
                    "bench_volume": self.bench_volumes(d).first().map(|v| json!({"root": v.0, "free": v.1, "size": v.2,
                        "enough": v.1 >= crate::bench::NEEDS_FREE, "sustain": crate::bench::sustain_bytes(v.1, v.2)})),
                    "smart_since": self.smart_log.since(&d.key),
                    "flash_usage": self.history.usage.get(&d.key).map(|u| json!({
                        "first_seen": u["first_seen"], "last_seen": u["last_seen"], "connections": u["connections"],
                        "written": u["written"], "read": u["read"], "counted_since": u["counted_since"],
                    })),
                });
                if let Some(m) = &d.member {
                    disk["raid_member"] = m.clone();
                    disk["name"] = m["label"].clone();
                }
                if let Some((c, l)) = self.raid_logical(d) {
                    let mut members: Vec<&String> = Vec::new();
                    let mut member_status = serde_json::Map::new();
                    for m in c.members_of(l) {
                        let Some(x) = self.disks.get(&m.path) else { continue };
                        if !members.contains(&&x.key) {
                            members.push(&x.key);
                        }
                        // software RAID: the state of the disk in the array (its own page has its SMART)
                        if let (true, Some(st)) = (m.existing, &m.status) {
                            member_status.insert(x.key.clone(), json!(st));
                        }
                    }
                    disk["raid"] = json!({
                        "controller": c.name, "controller_status": c.status, "level": l.level, "status": l.status,
                        "array": l.array, "members": members, "member_status": member_status,
                    });
                    if let Some(n) = &l.name {
                        disk["name"] = json!(n);
                        if d.synthetic {
                            disk["model"] = json!(n);
                        }
                    }
                } else if d.volume {
                    let model = self.windows_info(d)["model"].as_str().unwrap_or("").to_string();
                    disk["raid"] = json!({"tool_missing": crate::raid::tool_for(&model), "members": []});
                }
                if d.volume {
                    disk["smart"]["error"] = Value::Null;
                    disk["smart"]["error_detail"] = Value::Null;
                }
                if cfg!(target_os = "linux") {
                    disk["block"] = d.block.clone();
                    disk["filesystems"] = d.filesystems.clone();
                    disk["partitions"] = d.partitions.clone();
                    disk["btrfs"] = d.btrfs.clone();
                }
                disk
            })
            .collect();
        json!({
            "version": 1,
            "format": "raw",
            "generated": now(),
            "daemon": {
                "version": VERSION, "os": std::env::consts::OS, "pid": std::process::id(), "started": self.started,
                "smart_interval": self.cfg.smart_interval, "temp_interval": self.cfg.temp_interval,
                "smartctl": true, "smartctl_path": self.smartctl.exe,
                "request_group": if cfg!(target_os = "linux") { json!(self.cfg.request_group) } else { Value::Null },
                "btrfs": linux_flag(LinuxFlag::Btrfs), "drivetemp": linux_flag(LinuxFlag::Drivetemp),
            },
            "disks": disks,
        })
    }

    fn write_state(&mut self) {
        match atomic_write(&paths::state_file(), &self.build_state().to_string()) {
            Ok(()) => self.dirty = false,
            Err(e) => log(&format!("cannot write state: {e}")),
        }
    }
}

enum LinuxFlag {
    Btrfs,
    Drivetemp,
}

fn linux_flag(f: LinuxFlag) -> Value {
    #[cfg(target_os = "linux")]
    {
        json!(match f {
            LinuxFlag::Btrfs => crate::linux::has_btrfs(),
            LinuxFlag::Drivetemp => crate::linux::drivetemp_loaded(),
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = f;
        Value::Null
    }
}

fn write_no_smartctl_state() {
    let st = json!({
        "version": 1, "format": "raw", "generated": now(),
        "daemon": {"version": VERSION, "os": std::env::consts::OS, "pid": std::process::id(), "smartctl": false},
        "disks": [],
    });
    let _ = atomic_write(&paths::state_file(), &st.to_string());
}

/// Collector main loop; returns when `stop` is set.
pub fn run(stop: Arc<AtomicBool>) {
    paths::ensure_dirs();
    log(&format!("Disk Guardian collector {VERSION} starting"));
    let exe = loop {
        if let Some(exe) = find_smartctl() {
            break exe;
        }
        log("smartctl not found");
        write_no_smartctl_state();
        for _ in 0..60 {
            if stop.load(Ordering::SeqCst) {
                return;
            }
            thread::sleep(Duration::from_secs(1));
        }
    };
    log(&format!("using {}", exe.display()));
    let mut c = Collector::new(exe);
    #[cfg(target_os = "linux")]
    crate::linux::secure_requests_dir(&paths::requests_dir(), &c.cfg.request_group);
    c.discover();
    // the disk list goes out right away; SMART data and temperatures follow
    c.write_state();
    let (mut last_disc, mut last_hist, mut last_save, mut last_write, mut last_native) = (now(), 0u64, now(), now(), now());
    let mut jobs: Vec<thread::JoinHandle<ScanResult>> = Vec::new();
    while !stop.load(Ordering::SeqCst) {
        let tick = Instant::now();
        c.process_requests();
        let t = now();
        // Windows: a plugged-in / removed disk shows up within seconds, not at the next discovery
        if t.saturating_sub(last_native) >= NATIVE_POLL {
            last_native = t;
            if c.refresh_native() {
                last_disc = 0;
            }
        }
        if t.saturating_sub(last_disc) >= DISCOVER_INTERVAL {
            last_disc = t;
            c.discover();
        }
        c.poll_windows(false);
        c.poll_raid(false);
        c.fix_keys();
        // SMART reads on worker threads, one per disk and a few disks at a time: a slow
        // or hanging disk never blocks the others, temperatures, requests or the state file
        let (done, running): (Vec<_>, Vec<_>) = jobs.into_iter().partition(|h| h.is_finished());
        jobs = running;
        for h in done {
            if let Ok(r) = h.join() {
                c.apply_scan(r);
            }
        }
        while jobs.len() < PARALLEL_SCANS {
            let due = c.disks.values().filter(|d| d.next_scan <= t && !d.scanning && !c.temp_jobs.contains_key(&d.path) && !d.external && !d.volume && !c.erasing(&d.key)).map(|d| d.path.clone()).min();
            let Some(path) = due else { break };
            let wake = c.wake.remove(&path);
            let Some(req) = c.scan_req(&path, wake) else { break };
            if let Some(d) = c.disks.get_mut(&path) {
                d.scanning = true;
            }
            c.dirty = true;
            let sc = c.smartctl.clone();
            jobs.push(thread::spawn(move || scan_io(&sc, req)));
        }
        c.temp_tick(false);
        c.sync_read_tests();
        if t.saturating_sub(last_hist) >= HISTORY_SAMPLE {
            last_hist = t;
            c.sample_history();
            c.dirty = true;
        }
        if t.saturating_sub(last_save) >= 600 {
            last_save = t;
            c.history.save();
        }
        if c.dirty || t.saturating_sub(last_write) >= STATE_MAX_AGE {
            last_write = t;
            c.write_state();
        }
        if let Some(rest) = Duration::from_secs(1).checked_sub(tick.elapsed()) {
            thread::sleep(rest);
        }
    }
    c.stop_tests();
    c.history.dirty = true;
    c.history.save();
    log("collector stopped");
}

/// `disk-guardian --once`: read every disk once and print the raw state.
pub fn once() {
    let Some(exe) = find_smartctl() else {
        eprintln!("smartctl not found");
        std::process::exit(1);
    };
    let mut c = Collector::new(exe);
    c.discover();
    c.poll_windows(true);
    c.poll_raid(true);
    let paths: Vec<String> = c.disks.iter().filter(|(_, d)| !d.external && !d.volume).map(|(p, _)| p.clone()).collect();
    for p in paths {
        c.scan_disk(&p, false);
    }
    c.fix_keys();
    println!("{}", serde_json::to_string_pretty(&c.build_state()).unwrap_or_default());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drive_that_waits_for_its_password() {
        let js = |s: Value| json!({"model_name": "X", "ata_security": s});
        assert!(password_locked(Some(&js(json!({"state": 39, "string": "ENABLED, PW level HIGH, **LOCKED** [SEC4]", "enabled": true, "locked": true})))));
        // a password is set, but it was entered when the computer started
        assert!(!password_locked(Some(&js(json!({"state": 35, "enabled": true, "frozen": true, "locked": false})))));
        assert!(!password_locked(Some(&js(json!({"state": 41, "enabled": false, "frozen": true})))));
        assert!(!password_locked(Some(&json!({"model_name": "X"}))));
        assert!(!password_locked(None));
    }

    /// No test may start on such a drive: every block would be called bad.
    #[test]
    fn no_test_on_a_locked_drive() {
        let mut c = Collector::new("smartctl".into());
        let mut d = Disk::new("/dev/sda".to_string(), None);
        d.key = "K".into();
        d.raw = Some(json!({"user_capacity": {"bytes": 500_107_862_016u64}, "ata_security": {"enabled": true, "locked": true}}));
        c.disks.insert("/dev/sda".into(), d);
        for mode in [crate::surface::Mode::Read, crate::surface::Mode::Refresh] {
            c.start_surface("K", None, mode, &Value::Null, false);
            assert!(!c.read_tests.contains_key("K"));
        }
    }

    /// A drive that answers late must not hold up the main loop nor the other drives.
    #[test]
    fn a_slow_temperature_read_blocks_nothing() {
        let dir = std::env::temp_dir().join(format!("dg-slowtemp-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let answer = r#"{"temperature":{"current":41}}"#;
        #[cfg(windows)]
        let (name, text) = ("fake.cmd", format!("@echo off\r\necho %* | findstr sdb >nul && ping -n 4 127.0.0.1 >nul\r\necho {answer}\r\n"));
        #[cfg(not(windows))]
        let (name, text) = ("fake.sh", format!("#!/bin/sh\ncase \"$*\" in *sdb*) sleep 3;; esac\necho '{answer}'\n"));
        let exe = dir.join(name);
        fs::write(&exe, text).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let mut c = Collector::new(exe);
        for p in ["/dev/sda", "/dev/sdb"] {
            let mut d = Disk::new(p.to_string(), None);
            d.smart_updated = Some(1);
            c.disks.insert(p.to_string(), d);
        }
        // (seconds until both have a temperature, longest single call)
        let (start, mut longest, mut fast) = (Instant::now(), Duration::ZERO, None);
        while c.disks["/dev/sdb"].temp.is_none() && start.elapsed().as_secs() < 20 {
            let call = Instant::now();
            c.temp_tick(false);
            longest = longest.max(call.elapsed());
            if fast.is_none() && c.disks["/dev/sda"].temp == Some(41) {
                fast = Some(start.elapsed());
                assert!(c.disks["/dev/sdb"].temp.is_none());
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(c.disks["/dev/sdb"].temp, Some(41));
        assert!(fast.is_some_and(|t| t < Duration::from_secs(2)), "{fast:?}");
        assert!(longest < Duration::from_millis(500), "{longest:?}");
        assert!(c.temp_jobs.is_empty());
    }

    #[test]
    fn mount_points_of_the_system() {
        let m = mount_points("22 1 8:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw\n90 22 8:17 / /media/me/My\\040Disk rw - exfat /dev/sdb1 rw\n");
        assert!(m.len() == 2 && m.contains("/") && m.contains("/media/me/My Disk"), "{m:?}");
    }

    #[test]
    fn removable_events_count_only_this_connection_since_boot() {
        let log = json!([
            {"dr": 5, "id": 51, "boot": 1, "count": 3},  // this connection
            {"dr": 5, "id": 51, "boot": 0, "count": 7},  // DR5 before the reboot: another drive
            {"dr": 2, "id": 51, "boot": 1, "count": 11}, // the drive that had this number before
            {"dr": 5, "id": 7, "boot": 1, "count": 1},
        ]);
        assert_eq!(removable_events(&log, Some(5)), json!({"bad_blocks": 1, "controller": 0, "paging": 3, "retried": 0}));
        assert_eq!(removable_events(&log, None), json!({"bad_blocks": 0, "controller": 0, "paging": 0, "retried": 0}));
        assert_eq!(removable_events(&Value::Null, Some(5))["paging"], 0);
    }
}
