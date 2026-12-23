//! Windows: list the physical disks straight from the storage driver (DeviceIoControl),
//! the way dedicated disk tools do. It takes a few milliseconds, needs no administrator
//! rights and does not depend on PowerShell / WMI, which can take 30 s and more on some
//! systems (first `Get-Disk` call waits for the Storage Spaces SMP service).
//!
//! Gives the same fields as the `Get-Disk` query in collector.rs (number, serial, model,
//! size, bus_type, volumes) plus `media` (hdd / ssd, from the seek penalty) and
//! `removable`. Health, event log counts and volume health still come from PowerShell.

use serde_json::{json, Value};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
const IOCTL_DISK_GET_DRIVE_GEOMETRY_EX: u32 = 0x0007_00A0;
const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;
const IOCTL_DISK_IS_WRITABLE: u32 = 0x0007_0024;
const ERROR_WRITE_PROTECT: u32 = 19;
const STORAGE_DEVICE_PROPERTY: i32 = 0;
const STORAGE_DEVICE_SEEK_PENALTY_PROPERTY: i32 = 7;
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
/// PhysicalDrive numbers probed (numbers can have gaps after a disk is removed)
const MAX_DISKS: u32 = 64;

/// STORAGE_BUS_TYPE -> the name Get-Disk uses for BusType
fn bus_name(t: i32) -> &'static str {
    match t {
        1 => "SCSI",
        2 => "ATAPI",
        3 => "ATA",
        4 => "1394",
        5 => "SSA",
        6 => "Fibre Channel",
        7 => "USB",
        8 => "RAID",
        9 => "iSCSI",
        10 => "SAS",
        11 => "SATA",
        12 => "SD",
        13 => "MMC",
        14 => "Virtual",
        15 => "File Backed Virtual",
        16 => "Storage Spaces",
        17 => "NVMe",
        18 => "SCM",
        19 => "UFS",
        _ => "Unknown",
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct Handle(HANDLE);

// SAFETY: a Windows handle belongs to the process, not to a thread
unsafe impl Send for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// Open a device for queries only (no read / write access: no admin rights needed,
/// and the disk is not touched).
fn open(path: &str) -> Option<Handle> {
    let p = wide(path);
    let h = unsafe {
        CreateFileW(p.as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut())
    };
    (h != INVALID_HANDLE_VALUE && !h.is_null()).then_some(Handle(h))
}

fn ioctl(h: &Handle, code: u32, input: &[u8], out: &mut [u8]) -> Option<usize> {
    let mut got = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            h.0,
            code,
            if input.is_empty() { null() } else { input.as_ptr() as *const c_void },
            input.len() as u32,
            out.as_mut_ptr() as *mut c_void,
            out.len() as u32,
            &mut got,
            null_mut(),
        )
    };
    (ok != 0).then_some(got as usize)
}

fn u32_at(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(off..off + 4)?.try_into().ok()?))
}

fn i64_at(b: &[u8], off: usize) -> Option<i64> {
    Some(i64::from_le_bytes(b.get(off..off + 8)?.try_into().ok()?))
}

/// NUL-terminated ASCII string at `off` inside the descriptor (0 = not present).
fn str_at(b: &[u8], off: u32) -> String {
    let off = off as usize;
    if off == 0 || off >= b.len() {
        return String::new();
    }
    let end = b[off..].iter().position(|&c| c == 0).map(|e| off + e).unwrap_or(b.len());
    String::from_utf8_lossy(&b[off..end]).trim().to_string()
}

/// STORAGE_PROPERTY_QUERY {PropertyId, QueryType = standard, AdditionalParameters[1]}
fn query(prop: i32) -> [u8; 12] {
    let mut q = [0u8; 12];
    q[..4].copy_from_slice(&prop.to_le_bytes());
    q
}

/// Drives that did not answer how large they are for a long time (a defect, or a locked
/// drive behind a USB adapter). Every question blocks for a minute, and with it the list
/// of all other disks: they are left alone for a while.
static STUCK: Mutex<Vec<(String, Instant)>> = Mutex::new(Vec::new());
const STUCK_PAUSE: Duration = Duration::from_secs(600);
/// Drives that have told their size: these may take their time (a hard disk that spins up).
static ANSWERED: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// How long the list waits for a drive that has not (below the limit in collector.rs).
const FIRST_ANSWER: Duration = Duration::from_secs(3);

fn set_stuck(id: &str, stuck: bool) {
    let mut s = STUCK.lock().unwrap();
    s.retain(|x| x.0 != id);
    if stuck {
        s.push((id.to_string(), Instant::now()));
    }
}

/// The size of disk `n`. Err: it does not answer, or only after a long time. A late answer
/// still counts, the next list has it.
fn disk_size(n: u32, id: &str) -> Result<Option<i64>, ()> {
    let (tx, rx) = std::sync::mpsc::channel();
    let name = id.to_string();
    std::thread::spawn(move || {
        let asked = Instant::now();
        // DISK_GEOMETRY_EX: DiskSize @24 (no media in a card reader -> fails)
        let mut g = [0u8; 256];
        let size = open(&format!(r"\\.\PhysicalDrive{n}"))
            .and_then(|h| ioctl(&h, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], &mut g))
            .and_then(|_| i64_at(&g, 24))
            .filter(|&s| s > 0);
        let stuck = size.is_none() && asked.elapsed() >= FIRST_ANSWER;
        set_stuck(&name, stuck);
        if size.is_some() {
            let mut a = ANSWERED.lock().unwrap();
            if !a.contains(&name) {
                a.push(name);
            }
        }
        let _ = tx.send(if stuck { Err(()) } else { Ok(size) });
    });
    if ANSWERED.lock().unwrap().iter().any(|x| x == id) {
        return rx.recv().unwrap_or(Err(()));
    }
    match rx.recv_timeout(FIRST_ANSWER) {
        Ok(r) => r,
        Err(_) => {
            set_stuck(id, true);
            // it may have answered in this very moment
            match rx.try_recv() {
                Ok(r) => { set_stuck(id, r.is_err()); r }
                Err(_) => Err(()),
            }
        }
    }
}

fn disk_info(n: u32) -> Option<Value> {
    let h = open(&format!(r"\\.\PhysicalDrive{n}"))?;
    // STORAGE_DEVICE_DESCRIPTOR: removable @10, vendor / product / serial offsets @12/16/24, bus type @28
    let mut d = vec![0u8; 1024];
    let got = ioctl(&h, IOCTL_STORAGE_QUERY_PROPERTY, &query(STORAGE_DEVICE_PROPERTY), &mut d)?;
    d.truncate(got);
    let vendor = str_at(&d, u32_at(&d, 12).unwrap_or(0));
    let product = str_at(&d, u32_at(&d, 16).unwrap_or(0));
    let serial = str_at(&d, u32_at(&d, 24).unwrap_or(0));
    let bus = u32_at(&d, 28).map(|b| b as i32).unwrap_or(0);
    let removable = d.get(10).copied().unwrap_or(0) != 0;
    // NVMe / SATA report "Samsung SSD 980" as product with an empty or generic vendor
    let model = if vendor.is_empty() || product.to_lowercase().starts_with(&vendor.to_lowercase()) || vendor.eq_ignore_ascii_case("ATA") || vendor.eq_ignore_ascii_case("NVMe") {
        product
    } else {
        format!("{vendor} {product}")
    };
    // DEVICE_SEEK_PENALTY_DESCRIPTOR: IncursSeekPenalty @8
    let mut sp = [0u8; 12];
    let media = ioctl(&h, IOCTL_STORAGE_QUERY_PROPERTY, &query(STORAGE_DEVICE_SEEK_PENALTY_PROPERTY), &mut sp)
        .filter(|&g| g >= 9)
        .map(|_| if sp[8] != 0 { "hdd" } else { "ssd" });
    let id = format!("{n}|{model}|{serial}");
    let paused = STUCK.lock().unwrap().iter().any(|x| x.0 == id && x.1.elapsed() < STUCK_PAUSE);
    let Some(size) = (if paused { None } else { disk_size(n, &id).ok() }) else {
        return Some(json!({
            "number": n, "serial": serial, "model": model, "size": null, "bus_type": bus_name(bus),
            "media": media, "removable": removable, "writable": null, "volumes": [], "source": "native", "stuck": true,
        }));
    };
    // write protected: an SD card with its lock switch on, or a flash drive that locked
    // itself at the end of its life (no media / other errors: unknown)
    let writable = match ioctl(&h, IOCTL_DISK_IS_WRITABLE, &[], &mut []) {
        Some(_) => Some(true),
        None if unsafe { GetLastError() } == ERROR_WRITE_PROTECT => Some(false),
        None => None,
    };
    Some(json!({
        "number": n, "serial": serial, "model": model, "size": size, "bus_type": bus_name(bus),
        "media": media, "removable": removable, "writable": writable, "volumes": [], "source": "native",
    }))
}

/// Drive letters with the disk numbers they live on (a spanned volume is on several).
fn volumes() -> Vec<(u32, Value)> {
    let mut out = Vec::new();
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root = wide(&format!(r"{letter}:\"));
        let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
        if kind != DRIVE_FIXED && kind != DRIVE_REMOVABLE {
            continue;
        }
        let Some(h) = open(&format!(r"\\.\{letter}:")) else { continue };
        // VOLUME_DISK_EXTENTS: count @0, extents from @8, 24 bytes each (DiskNumber first)
        let mut e = vec![0u8; 8 + 24 * 32];
        let Some(got) = ioctl(&h, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &[], &mut e) else { continue };
        drop(h);
        let count = u32_at(&e, 0).unwrap_or(0) as usize;
        // DISK_EXTENT: DiskNumber @0, StartingOffset @8, ExtentLength @16
        let extents: Vec<(u32, Option<u64>)> = (0..count).filter(|k| 8 + k * 24 + 24 <= got).filter_map(|k| {
            let at = 8 + k * 24;
            let end = i64_at(&e, at + 8).zip(i64_at(&e, at + 16)).map(|(s, l)| (s + l) as u64);
            u32_at(&e, at).map(|n| (n, end))
        }).collect();
        if extents.is_empty() {
            continue;
        }
        let mut label = [0u16; 261];
        let mut fs = [0u16; 261];
        let has_info = unsafe {
            GetVolumeInformationW(root.as_ptr(), label.as_mut_ptr(), 261, null_mut(), null_mut(), null_mut(), fs.as_mut_ptr(), 261)
        } != 0;
        // FVE_E_LOCKED_VOLUME: BitLocker, and nobody gave the key
        let locked = !has_info && unsafe { GetLastError() } == 0x8031_0000;
        let text = |b: &[u16]| String::from_utf16_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]);
        let (mut free, mut total) = (0u64, 0u64);
        let has_space = unsafe { GetDiskFreeSpaceExW(root.as_ptr(), null_mut(), &mut total, &mut free) } != 0;
        let v = json!({
            "letter": format!("{letter}:"),
            "label": if has_info { json!(text(&label)) } else { Value::Null },
            "fs": if has_info { json!(text(&fs)) } else { Value::Null },
            "size": if has_space { json!(total) } else { Value::Null },
            "free": if has_space { json!(free) } else { Value::Null },
            "health": Value::Null,
            "locked": locked,
        });
        for (n, end) in extents {
            let mut v = v.clone();
            v["end"] = json!(end); // where the volume ends on the disk (bytes)
            out.push((n, v));
        }
    }
    out
}

// ------------------------------------------------------------------ NVMe through the Windows driver
//
// smartctl cannot pass NVMe commands through some storage drivers, most often Intel
// RST / VMD (iaStorVD, bus type "RAID"): it gets no data, or a false "standby". Windows
// itself has a standard query for NVMe identify data and log pages
// (StorageAdapter/DeviceProtocolSpecificProperty) that stornvme and current RST drivers
// answer. The result is shaped like `smartctl -j` output so normalize.js reads it as is.

const STORAGE_ADAPTER_PROTOCOL_SPECIFIC_PROPERTY: i32 = 49;
const STORAGE_DEVICE_PROTOCOL_SPECIFIC_PROPERTY: i32 = 50;
const PROTOCOL_TYPE_NVME: u32 = 3;
const NVME_DATA_TYPE_IDENTIFY: u32 = 1;
const NVME_DATA_TYPE_LOG_PAGE: u32 = 2;
const NVME_LOG_HEALTH: u32 = 2;
const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
/// STORAGE_PROPERTY_QUERY header (PropertyId, QueryType) + STORAGE_PROTOCOL_SPECIFIC_DATA
const PSD_AT: usize = 8;
const PSD_LEN: usize = 40;

fn open_rw(path: &str) -> Option<Handle> {
    open_with(path, GENERIC_READ | GENERIC_WRITE)
}

fn open_with(path: &str, access: u32) -> Option<Handle> {
    let p = wide(path);
    let h = unsafe {
        CreateFileW(p.as_ptr(), access, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut())
    };
    (h != INVALID_HANDLE_VALUE && !h.is_null()).then_some(Handle(h))
}

/// One NVMe protocol-specific query: identify (`value` = CNS) or log page (`value` = LID).
/// None also when the answer is all zeros.
fn nvme_query(h: &Handle, data_type: u32, value: u32, sub: u32, len: usize) -> Option<Vec<u8>> {
    // Windows 10 answers every identify through the device property with the data of the
    // namespace, whatever was asked: about the controller, only the adapter is right
    let props: &[i32] = if data_type == NVME_DATA_TYPE_IDENTIFY && value != 0 {
        &[STORAGE_ADAPTER_PROTOCOL_SPECIFIC_PROPERTY]
    } else {
        &[STORAGE_DEVICE_PROTOCOL_SPECIFIC_PROPERTY, STORAGE_ADAPTER_PROTOCOL_SPECIFIC_PROPERTY]
    };
    props.iter().filter_map(|p| nvme_ask(h, *p, data_type, value, sub, len)).find(|d| d.iter().any(|&b| b != 0))
}

/// The same through one of the two properties; also an answer of only zeros.
fn nvme_ask(h: &Handle, prop: i32, data_type: u32, value: u32, sub: u32, len: usize) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; PSD_AT + PSD_LEN + len];
    buf[0..4].copy_from_slice(&prop.to_le_bytes());
    // protocol, data type, request value, request sub value, data offset, data length
    for (k, v) in [PROTOCOL_TYPE_NVME, data_type, value, sub, PSD_LEN as u32, len as u32].into_iter().enumerate() {
        buf[PSD_AT + k * 4..PSD_AT + k * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    let input = buf.clone();
    ioctl(h, IOCTL_STORAGE_QUERY_PROPERTY, &input, &mut buf)?;
    // STORAGE_PROTOCOL_DATA_DESCRIPTOR: Version, Size, then the protocol data header
    let off = u32_at(&buf, PSD_AT + 16).unwrap_or(0) as usize;
    let take = (u32_at(&buf, PSD_AT + 20).unwrap_or(0) as usize).min(len);
    let start = PSD_AT + off;
    (off >= PSD_LEN && take > 0 && start + take <= buf.len()).then(|| buf[start..start + take].to_vec())
}

fn le(b: &[u8], off: usize, n: usize) -> u64 {
    b.get(off..off + n).map(|s| s.iter().rev().fold(0u64, |a, &x| (a << 8) | u64::from(x))).unwrap_or(0)
}

fn ascii(b: &[u8], off: usize, n: usize) -> String {
    b.get(off..off + n).map(|s| String::from_utf8_lossy(s).trim_matches(|c: char| c == '\0' || c.is_whitespace()).to_string()).unwrap_or_default()
}

/// Kelvin -> Celsius (0 = not reported)
fn kelvin(k: u64) -> Option<i64> {
    (k > 0).then(|| k as i64 - 273)
}

/// NVMe health of PhysicalDriveN through the Windows storage driver, as smartctl-like
/// JSON (`path` is the smartctl device name it stands in for). Also returns the
/// identify controller data as hex for the Information tab.
pub fn nvme_read(n: i64, path: &str) -> Option<(Value, Option<String>)> {
    let dev = format!(r"\\.\PhysicalDrive{n}");
    let h = open_rw(&dev).or_else(|| open(&dev))?;
    let log = nvme_query(&h, NVME_DATA_TYPE_LOG_PAGE, NVME_LOG_HEALTH, 0, 512)?;
    let ctrl = nvme_query(&h, NVME_DATA_TYPE_IDENTIFY, 1, 0, 4096);
    let info = disk_info(n as u32).unwrap_or(Value::Null);

    let cw = le(&log, 0, 1);
    let temp = kelvin(le(&log, 1, 2));
    let sensors: Vec<i64> = (0..8).filter_map(|i| kelvin(le(&log, 200 + i * 2, 2))).collect();
    let health = json!({
        "critical_warning": cw,
        "temperature": temp,
        "available_spare": le(&log, 3, 1),
        "available_spare_threshold": le(&log, 4, 1),
        "percentage_used": le(&log, 5, 1),
        "data_units_read": le(&log, 32, 8),
        "data_units_written": le(&log, 48, 8),
        "host_reads": le(&log, 64, 8),
        "host_writes": le(&log, 80, 8),
        "controller_busy_time": le(&log, 96, 8),
        "power_cycles": le(&log, 112, 8),
        "power_on_hours": le(&log, 128, 8),
        "unsafe_shutdowns": le(&log, 144, 8),
        "media_errors": le(&log, 160, 8),
        "num_err_log_entries": le(&log, 176, 8),
        "warning_temp_time": le(&log, 192, 4),
        "critical_comp_time": le(&log, 196, 4),
        "temperature_sensors": sensors,
    });
    let size = info["size"].as_u64();
    let mut js = json!({
        "device": {"name": path, "type": "nvme", "protocol": "NVMe"},
        "model_name": info["model"], "serial_number": info["serial"],
        "smart_support": {"available": true, "enabled": true},
        "smart_status": {"passed": cw == 0, "nvme": {"value": cw}},
        "nvme_smart_health_information_log": health,
        "temperature": {"current": temp},
        "power_on_time": {"hours": le(&log, 128, 8)},
        "power_cycle_count": le(&log, 112, 8),
        "logical_block_size": 512,
        "user_capacity": {"bytes": size},
        "nvme_total_capacity": size,
        "smartctl": {"messages": [{"string": "read through the Windows storage driver", "severity": "information"}]},
        "disk_guardian_source": "windows-nvme",
    });
    if let Some(c) = ctrl.as_ref() {
        let (sn, mn, fr) = (ascii(c, 4, 20), ascii(c, 24, 40), ascii(c, 64, 8));
        if !mn.is_empty() {
            js["model_name"] = json!(mn);
        }
        if !sn.is_empty() {
            js["serial_number"] = json!(sn);
        }
        if !fr.is_empty() {
            js["firmware_version"] = json!(fr);
        }
        let ver = le(c, 80, 4);
        if ver > 0 {
            js["nvme_version"] = json!({"string": format!("{}.{}", ver >> 16, (ver >> 8) & 0xff), "value": ver});
        }
        let cap = le(c, 280, 8);
        if cap > 0 {
            js["nvme_total_capacity"] = json!(cap);
        }
        js["nvme_pci_vendor"] = json!({"id": le(c, 0, 2), "subsystem_id": le(c, 2, 2)});
        if let Some(w) = kelvin(le(c, 266, 2)) {
            js["nvme_warning_composite_temperature"] = json!(w);
        }
        if let Some(cc) = kelvin(le(c, 268, 2)) {
            js["nvme_critical_composite_temperature"] = json!(cc);
        }
    }
    let hex = ctrl.map(|c| c.iter().map(|x| format!("{x:02x}")).collect::<String>());
    Some((js, hex))
}

/// Every physical disk with its drive letters, sorted by disk number.
pub fn list() -> Vec<Value> {
    let mut disks: Vec<Value> = (0..MAX_DISKS).filter_map(disk_info).collect();
    for (n, v) in volumes() {
        if let Some(d) = disks.iter_mut().find(|d| d["number"] == n) {
            if let Some(a) = d["volumes"].as_array_mut() {
                a.push(v);
            }
        }
    }
    disks
}

// ------------------------------------------------------------------ live I/O counters

const IOCTL_DISK_PERFORMANCE: u32 = 0x0007_0020;

/// Read / write counters of PhysicalDrive `n` since boot (the ones Task Manager shows):
/// `(bytes read, bytes written, reads, writes, busy time, query time)`, times in 100 ns; the
/// busy time only means something as a difference between two calls.
/// No admin rights needed: the disk is opened for queries only.
pub fn io_counters(n: u32) -> Option<(u64, u64, u64, u64, u64, u64)> {
    let h = open(&format!(r"\\.\PhysicalDrive{n}"))?;
    // DISK_PERFORMANCE: BytesRead, BytesWritten, ReadTime, WriteTime, IdleTime (i64),
    // ReadCount, WriteCount, QueueDepth, SplitCount (u32), QueryTime (i64), ...
    let mut out = [0u8; 88];
    if ioctl(&h, IOCTL_DISK_PERFORMANCE, &[], &mut out)? < 64 {
        return None;
    }
    let read = i64_at(&out, 0)? as u64;
    let written = i64_at(&out, 8)? as u64;
    let idle = i64_at(&out, 32)? as u64;
    let reads = u32_at(&out, 40)? as u64;
    let writes = u32_at(&out, 44)? as u64;
    let query = i64_at(&out, 56)? as u64;
    Some((read, written, reads, writes, query.saturating_sub(idle), query))
}

/// The device object of PhysicalDrive `n` now: the M of \Device\HarddiskN\DRM. Windows
/// gives a drive a new M every time it is connected (the disk number N is reused), so
/// the System log's disk errors can be told apart per connection.
pub fn dr_number(n: u32) -> Option<u32> {
    use windows_sys::Win32::Storage::FileSystem::QueryDosDeviceW;
    let name = wide(&format!("PhysicalDrive{n}"));
    let mut buf = [0u16; 512];
    let got = unsafe { QueryDosDeviceW(name.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if got == 0 {
        return None;
    }
    let target = String::from_utf16_lossy(&buf[..buf[..got].iter().position(|&c| c == 0).unwrap_or(got)]);
    target.rsplit_once("\\DR").and_then(|(_, m)| m.parse().ok())
}

// ------------------------------------------------------------------ volume lock (write probe, repair)

const FSCTL_LOCK_VOLUME: u32 = 0x0009_0018;
const FSCTL_DISMOUNT_VOLUME: u32 = 0x0009_0020;

/// The volumes of one disk, locked and dismounted: while this lives Windows lets the
/// raw disk be written where those volumes are (a mounted volume's sectors cannot be).
/// Dropping it closes the handles; Windows mounts the volumes again on the next access.
pub struct VolumeLock {
    _handles: Vec<Handle>,
}

/// "\\?\Volume{guid}" of every volume, with or without a drive letter.
fn volume_names() -> Option<Vec<String>> {
    use windows_sys::Win32::Storage::FileSystem::{FindFirstVolumeW, FindNextVolumeW, FindVolumeClose};
    let mut names = Vec::new();
    let mut buf = [0u16; 260];
    let find = unsafe { FindFirstVolumeW(buf.as_mut_ptr(), buf.len() as u32) };
    if find == INVALID_HANDLE_VALUE || find.is_null() {
        return None;
    }
    loop {
        let name = String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())]);
        // "\\?\Volume{guid}\": the trailing backslash would open the root folder, not the volume
        names.push(name.trim_end_matches('\\').to_string());
        if unsafe { FindNextVolumeW(find, buf.as_mut_ptr(), buf.len() as u32) } == 0 {
            break;
        }
    }
    unsafe { FindVolumeClose(find) };
    Some(names)
}

/// A volume on a disk, for questions about its files (see files.rs).
pub struct DiskVolume {
    handle: Handle,
    /// "D:", or its GUID path when it has no drive letter
    pub name: String,
    /// where it lies on the disk (bytes)
    pub start: u64,
    pub len: u64,
    /// bytes per cluster; None: not NTFS, or spread over several disks
    pub cluster: Option<u64>,
}

const FSCTL_LOOKUP_STREAM_FROM_CLUSTER: u32 = 0x0009_01FC;

/// The streams on these clusters: (cluster, "\path\file:stream:type"). None: no answer.
fn streams_at(h: &Handle, clusters: &[u64]) -> Option<Vec<(u64, String)>> {
    // LOOKUP_STREAM_FROM_CLUSTER_INPUT: Flags, NumberOfClusters, Cluster[]
    let mut input = [0u32.to_le_bytes(), (clusters.len() as u32).to_le_bytes()].concat();
    input.extend(clusters.iter().flat_map(|c| c.to_le_bytes()));
    let mut size = 256 << 10;
    loop {
        let mut out = vec![0u8; size];
        // BufferSizeRequired @8: more matches than fit
        match ioctl(h, FSCTL_LOOKUP_STREAM_FROM_CLUSTER, &input, &mut out) {
            Some(_) if u32_at(&out, 8).unwrap_or(0) as usize <= size => return Some(crate::files::parse_streams(&out)),
            _ if size >= 16 << 20 => return None,
            _ => size *= 8,
        }
    }
}

impl DiskVolume {
    /// False only when the file system says that the cluster is free. (Windows refuses a
    /// whole look-up when one of its clusters is free.)
    pub fn in_use(&self, cluster: u64) -> bool {
        const FSCTL_GET_VOLUME_BITMAP: u32 = 0x0009_006F;
        const ERROR_MORE_DATA: u32 = 234;
        // VOLUME_BITMAP_BUFFER: StartingLcn @0 (rounded down), BitmapSize @8, bits from @16
        let (input, mut out, mut got) = (cluster.to_le_bytes(), [0u8; 32], 0u32);
        let ok = unsafe {
            DeviceIoControl(self.handle.0, FSCTL_GET_VOLUME_BITMAP, input.as_ptr() as *const c_void, 8,
                out.as_mut_ptr() as *mut c_void, out.len() as u32, &mut got, null_mut()) != 0 || GetLastError() == ERROR_MORE_DATA
        };
        let Some(bit) = i64_at(&out, 0).and_then(|s| cluster.checked_sub(s as u64)).filter(|b| ok && b / 8 + 16 < u64::from(got)) else { return true };
        out[16 + (bit / 8) as usize] >> (bit % 8) & 1 == 1
    }

    pub fn streams(&self, clusters: &[u64]) -> Option<Vec<(u64, String)>> {
        streams_at(&self.handle, clusters)
    }
}

/// The volumes on disk `n` (needs administrator rights).
pub fn disk_volumes(n: u32) -> Vec<DiskVolume> {
    use windows_sys::Win32::Storage::FileSystem::GetVolumePathNamesForVolumeNameW;
    const FSCTL_GET_NTFS_VOLUME_DATA: u32 = 0x0009_0064;
    let mut out = Vec::new();
    for name in volume_names().unwrap_or_default() {
        let Some(h) = open_with(&name, GENERIC_READ) else { continue };
        let mut e = vec![0u8; 8 + 24 * 32];
        let Some(got) = ioctl(&h, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &[], &mut e) else { continue };
        let count = u32_at(&e, 0).unwrap_or(0) as usize;
        // BytesPerCluster @44 of NTFS_VOLUME_DATA_BUFFER
        let mut data = [0u8; 256];
        let cluster = ioctl(&h, FSCTL_GET_NTFS_VOLUME_DATA, &[], &mut data)
            .and_then(|_| u32_at(&data, 44)).filter(|c| *c > 0 && count == 1).map(u64::from);
        let mut paths = [0u16; 1024];
        let mut len = 0u32;
        let ok = unsafe { GetVolumePathNamesForVolumeNameW(wide(&format!(r"{name}\")).as_ptr(), paths.as_mut_ptr(), paths.len() as u32, &mut len) };
        let path = String::from_utf16_lossy(&paths[..paths.iter().position(|&c| c == 0).unwrap_or(0)]);
        let shown = if ok != 0 && !path.is_empty() { path.trim_end_matches('\\').to_string() } else { name.clone() };
        for k in (0..count).map(|k| 8 + k * 24).filter(|k| k + 24 <= got) {
            if let (Some(d), Some(start), Some(len)) = (u32_at(&e, k), i64_at(&e, k + 8), i64_at(&e, k + 16)) {
                if d == n {
                    if let Some(handle) = open_with(&name, GENERIC_READ) {
                        out.push(DiskVolume { handle, name: shown.clone(), start: start as u64, len: len as u64, cluster });
                    }
                }
            }
        }
    }
    out
}

/// Lock and dismount every volume on disk `n` (with or without a drive letter).
/// Err("busy") when a volume is in use (an open file, a window on it).
pub fn lock_disk_volumes(n: u32) -> Result<VolumeLock, String> {
    let names = volume_names().ok_or("volumes cannot be listed")?;
    let mut handles = Vec::new();
    for name in names {
        let Some(h) = open_rw(&name) else { continue };
        let mut e = vec![0u8; 8 + 24 * 32];
        let Some(got) = ioctl(&h, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &[], &mut e) else { continue };
        let count = u32_at(&e, 0).unwrap_or(0) as usize;
        if !(0..count).any(|k| 8 + k * 24 + 4 <= got && u32_at(&e, 8 + k * 24) == Some(n)) {
            continue;
        }
        if ioctl(&h, FSCTL_LOCK_VOLUME, &[], &mut []).is_none() {
            return Err("busy".into()); // the volumes locked so far are unlocked on return
        }
        let _ = ioctl(&h, FSCTL_DISMOUNT_VOLUME, &[], &mut []);
        handles.push(h);
    }
    Ok(VolumeLock { _handles: handles })
}

/// The disks a volume lies on; `name` without a backslash at the end.
fn volume_disks(name: &str) -> Option<Vec<u32>> {
    let h = open(name)?;
    let mut e = vec![0u8; 8 + 24 * 32];
    let got = ioctl(&h, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &[], &mut e)?;
    let v: Vec<u32> = (0..u32_at(&e, 0)? as usize).filter(|k| 8 + k * 24 + 24 <= got).filter_map(|k| u32_at(&e, 8 + k * 24)).collect();
    (!v.is_empty()).then_some(v)
}

/// The disks this Windows needs to start: the one with its own volume and the one with
/// the boot (EFI) partition, which has no drive letter and is often on another disk.
/// None when that cannot be found out: then no disk may be erased.
pub fn boot_disks() -> Option<Vec<u32>> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let mut text = [0u16; 260];
    let mut len = std::mem::size_of_val(&text) as u32;
    // "\Device\HarddiskVolume5"
    let rc = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, wide(r"SYSTEM\Setup").as_ptr(), wide("SystemPartition").as_ptr(), RRF_RT_REG_SZ,
            null_mut(), text.as_mut_ptr() as *mut c_void, &mut len)
    };
    let part = String::from_utf16_lossy(&text[..text.iter().position(|&c| c == 0)?]);
    if rc != 0 || !part.starts_with(r"\Device\") {
        return None;
    }
    let sys = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let mut v = volume_disks(&format!(r"\\.\{sys}"))?;
    v.extend(volume_disks(&format!(r"\\.\GLOBALROOT{part}"))?);
    v.sort_unstable();
    v.dedup();
    Some(v)
}

/// A partition of disk `n` belongs to a dynamic disk or a storage pool: its data is part
/// of something larger that the volume list does not show.
pub fn pooled(n: u32) -> bool {
    const IOCTL_DISK_GET_DRIVE_LAYOUT_EX: u32 = 0x0007_0050;
    // first 8 bytes of the partition type: LDM data, LDM metadata, Storage Spaces
    const TYPES: [[u8; 8]; 3] = [[0xA0, 0x60, 0x9B, 0xAF, 0x31, 0x14, 0x62, 0x4F], [0xAA, 0xC8, 0x08, 0x58, 0x8F, 0x7E, 0xE0, 0x42],
        [0x8F, 0xAF, 0x5C, 0xE7, 0x80, 0xF6, 0xEE, 0x4C]];
    let Some(h) = open_with(&format!(r"\\.\PhysicalDrive{n}"), GENERIC_READ) else { return false };
    // DRIVE_LAYOUT_INFORMATION_EX: PartitionStyle @0 (0 = MBR, 1 = GPT), PartitionCount @4,
    // entries of 144 bytes from @48 with the partition type @32
    let mut out = vec![0u8; 48 + 144 * 128];
    if ioctl(&h, IOCTL_DISK_GET_DRIVE_LAYOUT_EX, &[], &mut out).is_none() {
        return false; // no partition table
    }
    let (style, count) = (u32_at(&out, 0).unwrap_or(2), u32_at(&out, 4).unwrap_or(0) as usize);
    out[48..].chunks_exact(144).take(count).any(|p| match style {
        0 => p[32] == 0x42,
        1 => TYPES.iter().any(|t| p[32..40] == t[..]),
        _ => false,
    })
}

/// Build number of Windows (18362: Windows 10 1903, 22000: the first Windows 11).
pub fn windows_build() -> u32 {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let mut text = [0u16; 32];
    let mut len = std::mem::size_of_val(&text) as u32;
    let rc = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, wide(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion").as_ptr(), wide("CurrentBuildNumber").as_ptr(), RRF_RT_REG_SZ,
            null_mut(), text.as_mut_ptr() as *mut c_void, &mut len)
    };
    if rc == 0 { String::from_utf16_lossy(&text).trim_end_matches('\0').parse().unwrap_or(0) } else { 0 }
}

/// An NVMe drive behind the Windows driver, opened for a secure erase (erase.rs).
pub struct NvmeDisk(Handle);

impl NvmeDisk {
    pub fn open(n: u32) -> Option<NvmeDisk> {
        let h = open_rw(&format!(r"\\.\PhysicalDrive{n}"))?;
        // STORAGE_DEVICE_DESCRIPTOR: bus type @28; not a USB case or a RAID driver
        let mut d = vec![0u8; 1024];
        ioctl(&h, IOCTL_STORAGE_QUERY_PROPERTY, &query(STORAGE_DEVICE_PROPERTY), &mut d)?;
        (bus_name(u32_at(&d, 28)? as i32) == "NVMe").then_some(NvmeDisk(h))
    }

    pub fn identify(&self, cns: u8) -> Option<Vec<u8>> {
        // identify namespace wants the namespace: always 1, a drive with more is refused
        nvme_query(&self.0, NVME_DATA_TYPE_IDENTIFY, cns.into(), u32::from(cns == 0), 4096)
            .or_else(|| if cns == 2 { self.active_namespaces() } else { None })
    }

    /// The list of active namespaces, for Windows 10, which does not pass that question
    /// on: every number the drive may use is asked for. None when one gave no answer.
    fn active_namespaces(&self) -> Option<Vec<u8>> {
        let max = le(&self.identify(1)?, 516, 4) as u32;
        if !(1..=1024).contains(&max) {
            return None;
        }
        let mut list = vec![0u8; 4096];
        let mut n = 0;
        for id in 1..=max {
            // an inactive namespace is all zeros
            let data = nvme_ask(&self.0, STORAGE_ADAPTER_PROTOCOL_SPECIFIC_PROPERTY, NVME_DATA_TYPE_IDENTIFY, 0, id, 4096)?;
            if data.iter().any(|&b| b != 0) {
                list[n * 4..n * 4 + 4].copy_from_slice(&id.to_le_bytes());
                n += 1;
                if n == 2 {
                    break; // more than one is all that matters
                }
            }
        }
        (n > 0).then_some(list)
    }

    pub fn sanitize_log(&self) -> Option<Vec<u8>> {
        nvme_query(&self.0, NVME_DATA_TYPE_LOG_PAGE, 0x81, 0, 512)
    }

    /// Sanitize the whole drive. Err: the Windows error code.
    pub fn sanitize(&mut self, crypto: bool) -> Result<(), u32> {
        const IOCTL_STORAGE_REINITIALIZE_MEDIA: u32 = 0x002D_9640;
        // STORAGE_REINITIALIZE_MEDIA: Version, Size, TimeoutInSeconds, SanitizeOption
        // (bits 0-3: 1 = block erase, 2 = crypto erase; bit 4: 0 = the drive may leave the failure state)
        let input = [16u32, 16, 3 * 3600, if crypto { 2 } else { 1 }].map(u32::to_le_bytes).concat();
        match ioctl(&self.0, IOCTL_STORAGE_REINITIALIZE_MEDIA, &input, &mut []) {
            Some(_) => Ok(()),
            None => Err(unsafe { GetLastError() }),
        }
    }

    /// Format with secure erase on Windows 10, whose NVMe driver turns SCSI SANITIZE into
    /// Format NVM (block erase: user data erase; keeps the sector size). Returns when the
    /// drive is done. The _EX variant of this request is only let through in WinPE.
    pub fn format(&mut self, crypto: bool) -> Result<(), String> {
        // SANITIZE; service action 2 = block erase, 3 = cryptographic erase; the "return
        // at once" bit must be 0
        let cdb = [0x48, if crypto { 3 } else { 2 }, 0, 0, 0, 0, 0, 0, 0, 0];
        let (status, sense) = scsi_pass_through(&self.0, &cdb, false, &mut [], 2 * 3600).map_err(|e| match e {
            5 => "locked".into(),
            e => format!("refused {e:#x}"),
        })?;
        scsi_result(status, &sense)
    }
}

const SENSE: usize = 32;

/// One SCSI command: its status and sense data. Without `write`, a buffer is read into.
/// Err: the Windows error code.
fn scsi_pass_through(h: &Handle, cdb: &[u8], write: bool, data: &mut [u8], secs: u32) -> Result<(u8, [u8; SENSE]), u32> {
    const IOCTL_SCSI_PASS_THROUGH: u32 = 0x0004_D004;
    #[repr(C)]
    struct ScsiPassThrough {
        length: u16,
        scsi_status: u8,
        path_id: u8,
        target_id: u8,
        lun: u8,
        cdb_length: u8,
        sense_info_length: u8,
        data_in: u8,
        data_transfer_length: u32,
        time_out_value: u32,
        data_buffer_offset: usize,
        sense_info_offset: u32,
        cdb: [u8; 16],
    }
    const LEN: usize = std::mem::size_of::<ScsiPassThrough>();
    const _: () = assert!(LEN == if cfg!(target_pointer_width = "64") { 56 } else { 44 });
    // header, sense data, then the data on a multiple of 16
    const DATA: usize = (LEN + SENSE).next_multiple_of(16);
    let mut c = [0u8; 16];
    c[..cdb.len()].copy_from_slice(cdb);
    let p = ScsiPassThrough { length: LEN as u16, scsi_status: 0, path_id: 0, target_id: 0, lun: 0, cdb_length: cdb.len() as u8, sense_info_length: SENSE as u8,
        // 0 = out, 1 = in, 2 = no data
        data_in: if data.is_empty() { 2 } else { u8::from(!write) }, data_transfer_length: data.len() as u32, time_out_value: secs,
        data_buffer_offset: if data.is_empty() { 0 } else { DATA }, sense_info_offset: LEN as u32, cdb: c };
    let mut buf = vec![0u8; if data.is_empty() { LEN + SENSE } else { DATA + data.len() }];
    // SAFETY: plain data of LEN bytes, copied to the start of a longer buffer
    unsafe { std::ptr::copy_nonoverlapping(&p as *const ScsiPassThrough as *const u8, buf.as_mut_ptr(), LEN) };
    if write && !data.is_empty() {
        buf[DATA..].copy_from_slice(data);
    }
    let input = buf.clone();
    if ioctl(h, IOCTL_SCSI_PASS_THROUGH, &input, &mut buf).is_none() {
        return Err(unsafe { GetLastError() });
    }
    if !write && !data.is_empty() {
        data.copy_from_slice(&buf[DATA..]);
    }
    Ok((buf[2], buf[LEN..LEN + SENSE].try_into().unwrap()))
}

/// Any drive, opened for commands of unlock.rs.
pub struct RawDisk {
    handle: Handle,
    pub bus: String,
}

impl RawDisk {
    pub fn open(n: u32) -> Option<RawDisk> {
        let h = open_rw(&format!(r"\\.\PhysicalDrive{n}"))?;
        let mut d = vec![0u8; 1024];
        ioctl(&h, IOCTL_STORAGE_QUERY_PROPERTY, &query(STORAGE_DEVICE_PROPERTY), &mut d)?;
        Some(RawDisk { bus: bus_name(u32_at(&d, 28)? as i32).to_string(), handle: h })
    }

    pub fn scsi(&self, cdb: &[u8], dir: crate::unlock::Dir, data: &mut [u8], secs: u32) -> Result<(u8, [u8; SENSE]), u32> {
        scsi_pass_through(&self.handle, cdb, dir == crate::unlock::Dir::Out, data, secs)
    }

    /// One ATA command through the Windows ATA driver: the status register. Err: the
    /// Windows error code.
    pub fn ata(&self, c: crate::unlock::Ata, dir: crate::unlock::Dir, data: &mut [u8], secs: u32) -> Result<u8, u32> {
        use crate::unlock::Dir;
        const IOCTL_ATA_PASS_THROUGH: u32 = 0x0004_D02C;
        #[repr(C)]
        struct AtaPassThrough {
            length: u16,
            /// 1 = drive ready, 2 = data in, 4 = data out
            flags: u16,
            path_id: u8,
            target_id: u8,
            lun: u8,
            reserved: u8,
            data_transfer_length: u32,
            time_out_value: u32,
            reserved2: u32,
            data_buffer_offset: usize,
            previous: [u8; 8],
            current: [u8; 8],
        }
        const LEN: usize = std::mem::size_of::<AtaPassThrough>();
        const _: () = assert!(LEN == if cfg!(target_pointer_width = "64") { 48 } else { 40 });
        const STATUS: usize = LEN - 2;
        let p = AtaPassThrough { length: LEN as u16, flags: 1 | match dir { Dir::None => 0, Dir::In => 2, Dir::Out => 4 }, path_id: 0, target_id: 0, lun: 0, reserved: 0,
            data_transfer_length: data.len() as u32, time_out_value: secs, reserved2: 0, data_buffer_offset: if data.is_empty() { 0 } else { LEN }, previous: [0; 8],
            current: [c.features, c.count, c.lba[0], c.lba[1], c.lba[2], 0, c.command, 0] };
        let mut buf = vec![0u8; LEN + data.len()];
        // SAFETY: plain data of LEN bytes, copied to the start of a buffer that is no shorter
        unsafe { std::ptr::copy_nonoverlapping(&p as *const AtaPassThrough as *const u8, buf.as_mut_ptr(), LEN) };
        if dir == Dir::Out {
            buf[LEN..].copy_from_slice(data);
        }
        let input = buf.clone();
        if ioctl(&self.handle, IOCTL_ATA_PASS_THROUGH, &input, &mut buf).is_none() {
            return Err(unsafe { GetLastError() });
        }
        if dir == Dir::In {
            data.copy_from_slice(&buf[LEN..]);
        }
        Ok(buf[STATUS])
    }
}

/// What disk `n` says it is, and its size if it answers that.
pub fn identity(n: u32) -> Option<(String, Option<u64>)> {
    let d = disk_info(n)?;
    Some((format!("{}|{}|{}", d["model"], d["serial"], d["bus_type"]), d["size"].as_u64()))
}

/// Something about disk `n` was changed: ask it again.
pub fn forget_stuck(n: u32) {
    let start = format!("{n}|");
    STUCK.lock().unwrap().retain(|x| !x.0.starts_with(&start));
}

/// The drive letters on disk `n`.
pub fn letters(n: u32) -> Vec<char> {
    volumes().into_iter().filter(|v| v.0 == n).filter_map(|v| v.1["letter"].as_str()?.chars().next()).collect()
}

pub fn read_only(n: u32) -> Option<bool> {
    disk_info(n)?["writable"].as_bool().map(|w| !w)
}

/// Windows was told to write to no USB drive at all (StorageDevicePolicies).
pub fn write_protect_policy() -> bool {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD};
    let (mut v, mut len) = (0u32, 4u32);
    let rc = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, wide(r"SYSTEM\CurrentControlSet\Control\StorageDevicePolicies").as_ptr(), wide("WriteProtect").as_ptr(), RRF_RT_REG_DWORD,
            null_mut(), &mut v as *mut u32 as *mut c_void, &mut len)
    };
    rc == 0 && v != 0
}

/// SCSI status and sense data (fixed format) of a finished command.
fn scsi_result(status: u8, sense: &[u8]) -> Result<(), String> {
    match (status, sense[2] & 0xF, sense[12]) {
        (0, ..) => Ok(()),
        // data protect, or "unknown command" from a drive that lists it as supported:
        // Windows 10 makes that out of "access denied"
        (_, 7, _) | (_, 5, 0x20) => Err("locked".into()),
        (s, key, asc) => Err(format!("refused {s:#04x}/{key:x}/{asc:02x}")),
    }
}

/// Make Windows read the partition table of disk `n` again (after it was overwritten).
pub fn update_properties(n: u32) {
    const IOCTL_DISK_UPDATE_PROPERTIES: u32 = 0x0007_0140;
    if let Some(h) = open_rw(&format!(r"\\.\PhysicalDrive{n}")) {
        let _ = ioctl(&h, IOCTL_DISK_UPDATE_PROPERTIES, &[], &mut []);
    }
}

/// The file belongs to the administrators or the system: only an elevated program can
/// have created it.
pub fn owned_by_admins(path: &std::path::Path) -> bool {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{IsWellKnownSid, WinBuiltinAdministratorsSid, WinLocalSystemSid, OWNER_SECURITY_INFORMATION};
    let name = wide(&path.to_string_lossy());
    let (mut owner, mut sd) = (null_mut(), null_mut());
    unsafe {
        let rc = GetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION, &mut owner, null_mut(), null_mut(), null_mut(), &mut sd);
        let ok = rc == 0 && !owner.is_null()
            && (IsWellKnownSid(owner, WinBuiltinAdministratorsSid) != 0 || IsWellKnownSid(owner, WinLocalSystemSid) != 0);
        if !sd.is_null() {
            LocalFree(sd);
        }
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only reads. Every system has at least the disk Windows itself is on.
    #[test]
    fn the_disks_windows_starts_from_are_known() {
        let boot = boot_disks().expect("SystemPartition");
        let sys = std::env::var("SystemDrive").unwrap();
        let own = volumes().into_iter().find(|v| v.1["letter"] == sys.as_str()).unwrap().0;
        println!("needed to start: {boot:?}, {sys} is on {own}; build {}", windows_build());
        assert!(boot.contains(&own));
        assert!(windows_build() > 10_000);
        assert_eq!(volume_disks(r"\\.\GLOBALROOT\Device\HarddiskVolume9999"), None);
    }

    #[test]
    fn result_of_a_scsi_command() {
        let sense = |key: u8, asc: u8| { let mut s = [0u8; 32]; (s[0], s[2], s[12]) = (0x70, key, asc); s };
        assert_eq!(scsi_result(2, &sense(5, 0x20)), Err("locked".into()));
        assert_eq!(scsi_result(0, &[0; 32]), Ok(()));
        assert_eq!(scsi_result(2, &sense(7, 0x20)), Err("locked".into()));
        assert_eq!(scsi_result(2, &sense(5, 0x24)), Err("refused 0x02/5/24".into()));
        assert!(scsi_result(8, &[0; 32]).is_err());
    }

    /// What the secure erase asks a drive before it starts. Only reads:
    /// cargo test nvme_drives_answer -- --ignored --nocapture
    #[test]
    #[ignore]
    fn nvme_drives_answer() {
        for n in 0..MAX_DISKS {
            let Some(h) = open(&format!(r"\\.\PhysicalDrive{n}")) else { continue };
            let d = NvmeDisk(h);
            let Some(c) = d.identify(1) else { continue };
            println!("one by one: {:?}", d.active_namespaces().map(|l| l[..8].to_vec()));
            println!("disk {n}: {} methods={:?} namespaces={} active={:?} ns={:?} sanitize log={:02x?} needed to start={:?} pooled={}", ascii(&c, 24, 40),
                crate::erase::methods(&c), le(&c, 516, 4), d.identify(2).map(|l| l[..8].to_vec()), d.identify(0).map(|x| le(&x, 0, 8)),
                d.sanitize_log().map(|l| l[..32].to_vec()), boot_disks().map(|b| b.contains(&n)), pooled(n));
        }
    }

    /// Asks Windows itself: the clusters of a file must lead back to its name. Only reads,
    /// but needs an administrator's console:
    /// cargo test clusters_lead_to_the_file -- --ignored --nocapture
    #[test]
    #[ignore]
    fn clusters_lead_to_the_file() {
        const FSCTL_GET_RETRIEVAL_POINTERS: u32 = 0x0009_0073;
        let path = std::env::temp_dir().join(format!("dg-cluster-{}.bin", std::process::id()));
        std::fs::write(&path, vec![7u8; 1 << 20]).unwrap();
        let h = open_with(&path.to_string_lossy(), GENERIC_READ).unwrap();
        // RETRIEVAL_POINTERS_BUFFER: ExtentCount @0, StartingVcn @8, then (NextVcn, Lcn)
        let mut out = vec![0u8; 4096];
        ioctl(&h, FSCTL_GET_RETRIEVAL_POINTERS, &0u64.to_le_bytes(), &mut out).unwrap();
        let lcn = i64_at(&out, 24).unwrap() as u64;
        drop(h);
        let drive = path.to_string_lossy()[..2].to_uppercase();
        let v = (0..MAX_DISKS).flat_map(disk_volumes).find(|v| v.name.to_uppercase() == drive).expect("the volume (run as administrator)");
        let place = v.start + lcn * v.cluster.expect("NTFS");
        let disk = volumes().iter().find(|x| x.1["letter"] == drive.as_str()).unwrap().0;
        let found = crate::files::at("", Some(disk), &[place / 4096 * 4096]);
        std::fs::remove_file(&path).unwrap();
        println!("{:?} unknown={}", found.files, found.unknown);
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        assert!(found.files.keys().any(|f| f.ends_with(&name)));
    }
}
