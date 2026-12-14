//! RAID: arrays and the disks in them, shown like any other disk.
//!
//! Hardware RAID controllers hide their disks: the OS sees one logical drive per array.
//!   Linux: smartctl reaches the disks through the controller's driver — HP / HPE Smart Array
//!     (hpsa, `-d cciss,N`), LSI / Broadcom MegaRAID and Dell PERC (megaraid_sas,
//!     `-d megaraid,N`), 3ware (`-d 3ware,N`), Areca (`-d areca,N`), Adaptec (aacraid,
//!     `-d aacraid,H,L,ID`); disks other drivers keep hidden (smartpqi, mpt3sas IR, ...) are
//!     read through their SCSI generic device (/dev/sgN). Full SMART data.
//!   Windows: smartctl cannot pass commands through the HPE and MegaRAID drivers; their own
//!     tools can, when installed: HPE ssacli and Broadcom StorCLI / Dell PERCCLI (status,
//!     the controller's SMART alert, temperature, media errors, SSD wear). Areca and Adaptec
//!     disks smartctl finds itself (--scan-open).
//! Software RAID (Linux md, ZFS pools): the disks are ordinary disks; the array, its level,
//! state and member disks are added as a volume.

use serde_json::{json, Value};
use std::collections::HashMap;
#[cfg(target_os = "linux")]
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::collector::run_capture;

/// Between the device smartctl opens and the -d type in the path of a disk behind a
/// controller ("/dev/sda#cciss,0", "/dev/bus/0#megaraid,8"); smartctl gets the part before it.
pub const SEP: char = '#';

/// The device smartctl opens for a disk path ("/dev/sda#cciss,0" -> "/dev/sda").
pub fn smart_dev(path: &str) -> &str {
    path.split(SEP).next().unwrap_or(path)
}

/// The model of a RAID controller's logical drive (vendor and model together): HP / HPE
/// "LOGICAL VOLUME", MegaRAID "MR9361-8i", Dell "PERC H730P Mini", Areca "ARC-1880-VOL#00",
/// IBM / Lenovo "ServeRAID", Adaptec "ASR8405" / "RAID 5", ...
pub fn is_logical_model(model: &str) -> bool {
    let m = model.to_uppercase();
    ["LOGICAL VOLUME", "PERC", "MEGARAID", "MR9", "SERVERAID", "-VOL#", "RAID"].iter().any(|p| m.contains(p))
        || m.split_whitespace().any(|w| w.starts_with("ASR") || w.starts_with("RS3") || w.starts_with("RS2"))
}

/// The tool that shows the disks behind a Windows logical drive of this model.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn tool_for(model: &str) -> Option<&'static str> {
    let m = model.to_uppercase();
    if m.contains("LOGICAL VOLUME") {
        Some("ssacli")
    } else if ["PERC", "MEGARAID", "MR9", "SERVERAID", "AVAGO", "LSI", "BROADCOM"].iter().any(|p| m.contains(p)) && is_logical_model(&m) {
        Some("storcli")
    } else {
        None
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Logical {
    pub id: String,
    /// shown name of a software array ("md0", pool "tank")
    pub name: Option<String>,
    pub array: Option<String>,
    /// "RAID 0", "RAID 1+0", "ZFS raidz1", ...
    pub level: Option<String>,
    pub status: Option<String>,
    /// device ("/dev/sda", "/dev/md0") or "zfs:<pool>"
    pub dev: Option<String>,
    /// Windows disk number (PhysicalDriveN)
    pub disk_number: Option<i64>,
    /// not a disk the OS lists (md / ZFS): the collector adds it as a volume
    pub virtual_volume: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Member {
    /// key of the disk in the collector ("/dev/sda#cciss,0", "hpssa:0:1I:1:1", "/dev/sgN";
    /// for software RAID: the ordinary disk, "/dev/sda")
    pub path: String,
    /// -d type smartctl needs ("cciss,N", "megaraid,N", ...)
    pub dev_type: Option<String>,
    /// Windows tools: smartctl-like data (no smartctl read)
    pub js: Option<Value>,
    pub serial: Option<String>,
    /// port:box:bay, enclosure:slot, or the index on the controller
    pub bay: String,
    pub array: Option<String>,
    pub status: Option<String>,
    /// an ordinary disk the OS lists (software RAID): not added again
    pub existing: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Controller {
    /// "Smart Array P440ar", "PERC H730P Mini", "Linux software RAID", "ZFS"
    pub name: String,
    pub slot: Option<String>,
    pub status: Option<String>,
    pub logicals: Vec<Logical>,
    pub members: Vec<Member>,
}

impl Controller {
    /// The disks that make up a logical drive: those of its array, or all the
    /// controller's disks when the arrays are not known.
    pub fn members_of(&self, l: &Logical) -> Vec<&Member> {
        match &l.array {
            Some(a) if self.members.iter().any(|m| m.array.is_some()) =>
                self.members.iter().filter(|m| m.array.as_ref() == Some(a)).collect(),
            _ => self.members.iter().collect(),
        }
    }

    /// Short name for labels: "Smart Array P440ar" -> "P440ar", "PERC H730P Mini" stays.
    pub fn short(&self) -> String {
        self.name.strip_prefix("Smart Array ").unwrap_or(&self.name).to_string()
    }
}

/// What the scan needs to know: the disks the OS lists.
#[derive(Clone, Debug, Default)]
pub struct Input {
    pub smartctl: PathBuf,
    /// Linux: lsblk disk paths
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub paths: Vec<String>,
    /// Windows: (disk number, model, size in bytes, bus type)
    #[cfg_attr(not(windows), allow(dead_code))]
    pub win: Vec<(i64, String, u64, String)>,
}

/// Result of one look at the controllers and arrays. `tools_missing`: Windows logical
/// drives whose disks need a tool that is not installed ("ssacli", "storcli").
#[derive(Debug, Default)]
pub struct Scan {
    pub controllers: Vec<Controller>,
    pub tools_missing: Vec<&'static str>,
}

/// Search the usual places and PATH for one of `names` (without .exe).
fn find_tool(dirs: &[&str], names: &[&str]) -> Option<PathBuf> {
    let ext = if cfg!(windows) { ".exe" } else { "" };
    let mut list: Vec<PathBuf> = Vec::new();
    let roots: Vec<PathBuf> = if cfg!(windows) {
        ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"].iter().filter_map(|v| std::env::var(v).ok()).map(PathBuf::from).collect()
    } else {
        vec![PathBuf::from("/")]
    };
    for root in &roots {
        for d in dirs {
            for n in names {
                list.push(root.join(d).join(format!("{n}{ext}")));
            }
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            for n in names {
                list.push(dir.join(format!("{n}{ext}")));
            }
        }
    }
    list.into_iter().find(|p| p.is_file())
}

/// HPE ssacli (or its older names) when installed.
pub fn find_ssacli() -> Option<PathBuf> {
    if cfg!(windows) {
        find_tool(&[r"Smart Storage Administrator\ssacli\bin", r"HP\hpssacli\bin", r"Compaq\Hpacucli\Bin"], &["ssacli", "hpssacli", "hpacucli"])
    } else {
        find_tool(&["usr/sbin", "opt/smartstorageadmin/ssacli/bin"], &["ssacli", "hpssacli", "hpacucli"])
    }
}

/// Broadcom StorCLI or Dell PERCCLI when installed.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn find_storcli() -> Option<PathBuf> {
    if cfg!(windows) {
        find_tool(&[r"Dell\SysMgt\perccli", r"Broadcom\StorCLI", r"LSI\StorCLI", "MegaRAID Storage Manager", r"Broadcom\MegaRAID Storage Manager"],
            &["storcli64", "perccli64", "storcli", "perccli"])
    } else {
        find_tool(&["opt/MegaRAID/storcli", "opt/MegaRAID/perccli", "usr/sbin"], &["storcli64", "perccli64", "storcli", "perccli"])
    }
}

// ------------------------------------------------------------------ HPE ssacli
/// One controller as `ssacli ctrl all show config detail` describes it.
#[derive(Debug, Default)]
pub struct SsaCtrl {
    pub name: String,
    pub props: HashMap<String, String>,
    pub lds: Vec<SsaItem>,
    pub pds: Vec<SsaItem>,
}

#[derive(Debug, Default)]
pub struct SsaItem {
    pub id: String,
    pub array: Option<String>,
    pub props: HashMap<String, String>,
}

/// Parse `ssacli ctrl all show config detail`. The layout is indentation: a controller
/// line at column 0, then "Array: A", "Logical Drive: 1" and "physicaldrive 1I:1:1"
/// blocks with "Key: Value" lines below them. Blocks this does not use (ports, cages,
/// "Mirror Group 0:" lists inside a logical drive, ...) are skipped with their contents.
pub fn parse_ssacli(text: &str) -> Vec<SsaCtrl> {
    enum Kind {
        Array(String),
        Ld(usize),
        Pd(usize),
        /// a heading without a value ("Unassigned", "HBA Drives"): disks below are listed
        Section,
        /// a "Key: Value" line: whatever is indented below it belongs to it
        Value,
    }
    let mut out: Vec<SsaCtrl> = Vec::new();
    let mut stack: Vec<(usize, Kind)> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_end();
        let t = line.trim_start();
        if t.is_empty() {
            continue;
        }
        let indent = line.len() - t.len();
        if indent == 0 {
            stack.clear();
            let l = t.to_lowercase();
            if l.contains(" in slot ") || l.contains("smart array") || l.contains("smart hba") {
                out.push(SsaCtrl { name: t.to_string(), ..Default::default() });
            }
            continue;
        }
        let Some(ctrl) = out.last_mut() else { continue };
        while stack.last().is_some_and(|(i, _)| *i >= indent) {
            stack.pop();
        }
        let in_ld = stack.iter().any(|(_, k)| matches!(k, Kind::Ld(_)));
        let in_value = stack.iter().any(|(_, k)| matches!(k, Kind::Value));
        let array = stack.iter().rev().find_map(|(_, k)| match k {
            Kind::Array(a) => Some(a.clone()),
            _ => None,
        });
        let lower = t.to_lowercase();
        // a disk heading: "physicaldrive 1I:1:1". The one-line form "physicaldrive 1I:1:1
        // (port 1I:box 1:bay 1, SAS HDD, 600 GB, OK)" only lists a disk again (drive cages,
        // mirror groups): its details are under the plain heading.
        if let Some(rest) = lower.strip_prefix("physicaldrive ") {
            if in_ld || in_value || rest.contains('(') {
                stack.push((indent, Kind::Value));
                continue;
            }
            let id = first_word(t, "physicaldrive ");
            let idx = match ctrl.pds.iter().position(|p| p.id == id) {
                Some(i) => {
                    if array.is_some() {
                        ctrl.pds[i].array = array;
                    }
                    i
                }
                None => {
                    ctrl.pds.push(SsaItem { id, array, props: HashMap::new() });
                    ctrl.pds.len() - 1
                }
            };
            stack.push((indent, Kind::Pd(idx)));
            continue;
        }
        let (key, value) = match t.split_once(':') {
            Some((k, v)) => (k.trim(), Some(v.trim())),
            None => (t, None),
        };
        let kl = key.to_lowercase();
        if !in_ld && !in_value {
            // "Array: A" (detail) / "Array A (SAS, Unused Space: 0 MB)" (short listing)
            let short_form = value.is_none() || key.contains('(');
            let arr = if kl == "array" {
                value.map(str::to_string)
            } else {
                lower.strip_prefix("array ").filter(|_| short_form).map(|_| first_word(t, "array "))
            };
            if let Some(a) = arr.filter(|a| !a.is_empty() && !a.contains(':')) {
                stack.push((indent, Kind::Array(a)));
                continue;
            }
            // "Logical Drive: 1" / "logicaldrive 1 (...)"
            let ld = if kl == "logical drive" {
                value.map(str::to_string)
            } else {
                lower.strip_prefix("logicaldrive ").filter(|_| short_form)
                    .map(|_| first_word(t, "logicaldrive "))
            };
            if let Some(id) = ld.filter(|id| !id.is_empty()) {
                ctrl.lds.push(SsaItem { id, array, props: HashMap::new() });
                stack.push((indent, Kind::Ld(ctrl.lds.len() - 1)));
                continue;
            }
        }
        let Some(value) = value else {
            stack.push((indent, if in_ld || in_value { Kind::Value } else { Kind::Section }));
            continue;
        };
        // a "Key: Value" line belongs to the block right above it
        let owner = match stack.last() {
            None => Some(&mut ctrl.props),
            Some((_, Kind::Ld(i))) => Some(&mut ctrl.lds[*i].props),
            Some((_, Kind::Pd(i))) => Some(&mut ctrl.pds[*i].props),
            _ => None,
        };
        if let Some(props) = owner {
            props.entry(key.to_string()).or_insert_with(|| value.to_string());
        }
        stack.push((indent, Kind::Value));
    }
    out
}

/// The word after an ASCII heading word ("physicaldrive 1I:1:1 ..." -> "1I:1:1").
fn first_word(t: &str, head: &str) -> String {
    t.get(head.len()..).unwrap_or("").split_whitespace().next().unwrap_or("").to_string()
}

fn num_prefix(s: &str) -> Option<f64> {
    let n: String = s.trim().chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    n.parse().ok()
}

/// "600 GB" / "1.2 TB" / "480.1 GB" -> bytes (ssacli rounds: decimal units).
fn size_bytes(s: &str) -> Option<u64> {
    let v = num_prefix(s)?;
    let unit = s.trim().trim_start_matches(|c: char| c.is_ascii_digit() || c == '.').trim().to_uppercase();
    let mul = match unit.as_str() {
        "KB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        "PB" => 1e15,
        _ => return None,
    };
    Some((v * mul) as u64)
}

/// "0" -> "RAID 0", "1+0" -> "RAID 1+0" (ssacli's "Fault Tolerance").
fn raid_level(ft: &str) -> String {
    let ft = ft.trim();
    if ft.to_uppercase().starts_with("RAID") { ft.to_string() } else { format!("RAID {ft}") }
}

/// "\\.\PHYSICALDRIVE1" -> 1
fn physical_drive(name: &str) -> Option<i64> {
    let u = name.to_uppercase();
    let i = u.find("PHYSICALDRIVE")?;
    u[i + "PHYSICALDRIVE".len()..].trim().parse().ok()
}

fn prop<'a>(p: &'a HashMap<String, String>, key: &str) -> Option<&'a str> {
    p.get(key).map(|s| s.trim()).filter(|s| !s.is_empty())
}

/// A disk's ssacli details as the smartctl JSON the rest of the app reads. The controller
/// watches SMART itself: its "Predictive Failure" is the disk's SMART failure.
pub fn pd_json(path: &str, p: &HashMap<String, String>) -> Value {
    let iface = prop(p, "Interface Type").unwrap_or("").to_string();
    let il = iface.to_lowercase();
    let ssd = il.contains("solid state") || il.contains("ssd") || il.contains("nvme");
    let protocol = if il.contains("sata") { "ATA" } else { "SCSI" };
    let rotation = if ssd { Some(0) } else { prop(p, "Rotational Speed").and_then(num_prefix).map(|v| v as i64) };
    let model = prop(p, "Model").map(|m| m.split_whitespace().collect::<Vec<_>>().join(" "));
    let status = prop(p, "Status").map(str::to_string);
    let sl = status.as_deref().unwrap_or("").to_lowercase();
    let wearout = prop(p, "SSD Smart Trip Wearout").is_some_and(|v| v.eq_ignore_ascii_case("true"));
    let passed = !(sl.starts_with("failed") || sl.contains("predictive failure") || wearout);
    let life = prop(p, "Usage remaining").and_then(num_prefix).map(|v| v.floor().clamp(0.0, 100.0) as i64);
    let int = |k: &str| prop(p, k).and_then(num_prefix).map(|v| v as i64);
    let mut js = json!({
        "device": {"name": path, "type": "ssacli", "protocol": protocol},
        "model_name": model,
        "serial_number": prop(p, "Serial Number"),
        "firmware_version": prop(p, "Firmware Revision"),
        "smart_support": {"available": true, "enabled": true},
        "smart_status": {"passed": passed},
        "disk_guardian": {
            "source": "ssacli", "status": status, "interface": iface, "life_remaining": life,
            "failure_reason": prop(p, "Last Failure Reason"),
        },
    });
    if let Some(r) = rotation {
        js["rotation_rate"] = json!(r);
    }
    if let Some(b) = prop(p, "Size").and_then(size_bytes) {
        js["user_capacity"] = json!({"bytes": b});
    }
    if let Some(c) = int("Current Temperature (C)").filter(|c| *c > 0) {
        js["temperature"] = json!({"current": c, "lifetime_max": int("Maximum Temperature (C)")});
    }
    if let Some(h) = int("Power On Hours") {
        js["power_on_time"] = json!({"hours": h});
    }
    js
}

/// ssacli's view -> controllers. Disk paths are "hpssa:<slot>:<bay>".
pub fn controllers_from(list: &[SsaCtrl]) -> Vec<Controller> {
    list.iter().map(|c| {
        let name_slot = c.name.to_lowercase().find(" in slot ").map(|i| (c.name[..i].trim(), c.name[i + 9..].split_whitespace().next()));
        let name = name_slot.map(|x| x.0).unwrap_or(c.name.as_str());
        let name = name.strip_prefix("HPE ").or_else(|| name.strip_prefix("HP ")).unwrap_or(name).to_string();
        let slot = prop(&c.props, "Slot").map(str::to_string).or_else(|| name_slot.and_then(|x| x.1).map(str::to_string));
        let tag = slot.clone().unwrap_or_else(|| "0".into());
        let logicals = c.lds.iter().map(|l| {
            let disk = prop(&l.props, "Disk Name");
            Logical {
                id: l.id.clone(),
                array: l.array.clone(),
                level: prop(&l.props, "Fault Tolerance").map(raid_level),
                status: prop(&l.props, "Status").map(str::to_string),
                dev: disk.filter(|d| d.starts_with("/dev/")).map(str::to_string),
                disk_number: disk.and_then(physical_drive),
                ..Default::default()
            }
        }).collect();
        let members = c.pds.iter().map(|d| {
            let path = format!("hpssa:{tag}:{}", d.id);
            Member {
                js: Some(pd_json(&path, &d.props)),
                path,
                dev_type: None,
                serial: prop(&d.props, "Serial Number").map(str::to_string),
                bay: d.id.clone(),
                array: d.array.clone(),
                status: prop(&d.props, "Status").map(str::to_string),
                ..Default::default()
            }
        }).collect();
        Controller {
            name,
            slot,
            status: prop(&c.props, "Controller Status").map(str::to_string),
            logicals,
            members,
        }
    }).collect()
}

/// Run ssacli; None when it is not installed or gave nothing.
fn ssacli_controllers() -> Option<Vec<Controller>> {
    let exe = find_ssacli()?;
    let mut cmd = Command::new(&exe);
    cmd.args(["ctrl", "all", "show", "config", "detail"]);
    let (_, out) = run_capture(cmd, Duration::from_secs(180));
    let list = controllers_from(&parse_ssacli(&out));
    (!list.is_empty()).then_some(list)
}


// ------------------------------------------------------------------ Broadcom StorCLI / Dell PERCCLI

/// A JSON value that may be a number or a string with a number in front ("  33C (91.40 F)").
#[cfg_attr(not(windows), allow(dead_code))]
fn jnum(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(num_prefix))
}

#[cfg_attr(not(windows), allow(dead_code))]
fn jstr(v: &Value) -> Option<String> {
    v.as_str().map(|s| s.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|s| !s.is_empty() && s != "-" && s != "N/A")
}

/// "558.375 GB" (storcli: binary units) -> bytes
#[cfg_attr(not(windows), allow(dead_code))]
fn size_bytes_bin(s: &str) -> Option<u64> {
    let v = num_prefix(s)?;
    let unit = s.trim().trim_start_matches(|c: char| c.is_ascii_digit() || c == '.').trim().to_uppercase();
    let mul = match unit.split_whitespace().next().unwrap_or("") {
        "KB" => 1u64 << 10,
        "MB" => 1 << 20,
        "GB" => 1 << 30,
        "TB" => 1 << 40,
        "PB" => 1 << 50,
        _ => return None,
    };
    Some((v * mul as f64) as u64)
}

/// "RAID10" -> "RAID 10"
#[cfg_attr(not(windows), allow(dead_code))]
fn storcli_level(t: &str) -> String {
    let t = t.trim();
    match t.to_uppercase().strip_prefix("RAID") {
        Some(rest) if !rest.is_empty() && !rest.starts_with(' ') => format!("RAID {rest}"),
        _ => t.to_string(),
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn storcli_vd_state(s: &str) -> String {
    match s.trim() {
        "Optl" => "OK",
        "Dgrd" => "Degraded",
        "Pdgd" => "Partially degraded",
        "OfLn" => "Offline",
        "Rec" => "Recovering",
        "Cac" => "OK",
        other => other,
    }.to_string()
}

#[cfg_attr(not(windows), allow(dead_code))]
fn storcli_pd_state(s: &str) -> String {
    match s.trim() {
        "Onln" | "JBOD" => "OK",
        "UGood" => "Unconfigured",
        "GHS" | "DHS" => "Hot spare",
        "Rbld" => "Rebuilding",
        "Cpybck" => "Copyback",
        "Offln" => "Offline",
        "Msng" => "Missing",
        "UBad" | "Failed" | "Fail" => "Failed",
        other => other,
    }.to_string()
}

/// The object of `obj` whose key ends with `suffix` ("Drive /c0/e32/s0 State").
#[cfg_attr(not(windows), allow(dead_code))]
fn ends<'a>(obj: &'a Value, suffix: &str) -> &'a Value {
    obj.as_object().and_then(|o| o.iter().find(|(k, _)| k.ends_with(suffix)).map(|(_, v)| v)).unwrap_or(&Value::Null)
}

/// One disk from storcli's `show all` as smartctl-like JSON. The controller reads the
/// disk's SMART status itself ("S.M.A.R.T alert flagged by drive", predictive failures).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn storcli_pd_json(path: &str, basic: &Value, state: &Value, attrs: &Value) -> Value {
    let intf = jstr(&basic["Intf"]).unwrap_or_default();
    let ssd = jstr(&basic["Med"]).is_some_and(|m| m.eq_ignore_ascii_case("SSD")) || intf.eq_ignore_ascii_case("NVMe");
    let protocol = if intf.eq_ignore_ascii_case("SATA") { "ATA" } else { "SCSI" };
    let vendor = jstr(&attrs["Manufacturer Id"]).filter(|v| !v.eq_ignore_ascii_case("ATA"));
    let model = jstr(&attrs["Model Number"]).or_else(|| jstr(&basic["Model"]));
    let model = match (vendor, model) {
        (Some(v), Some(m)) if protocol == "SCSI" && !m.to_uppercase().starts_with(&v.to_uppercase()) => Some(format!("{v} {m}")),
        (_, m) => m,
    };
    let pd_state = jstr(&basic["State"]).map(|s| storcli_pd_state(&s));
    let alert = jstr(&state["S.M.A.R.T alert flagged by drive"]).is_some_and(|v| v.eq_ignore_ascii_case("yes"));
    let predictive = jnum(&state["Predictive Failure Count"]).map(|v| v as i64);
    let passed = !(alert || predictive.unwrap_or(0) > 0 || pd_state.as_deref() == Some("Failed"));
    let mut js = json!({
        "device": {"name": path, "type": "storcli", "protocol": protocol},
        "model_name": model,
        "serial_number": jstr(&attrs["SN"]),
        "firmware_version": jstr(&attrs["Firmware Revision"]),
        "smart_support": {"available": true, "enabled": true},
        "smart_status": {"passed": passed},
        "disk_guardian": {
            "source": "storcli", "status": pd_state, "interface": intf, "media": if ssd { "ssd" } else { "hdd" },
            "media_errors": jnum(&state["Media Error Count"]).map(|v| v as i64),
            "other_errors": jnum(&state["Other Error Count"]).map(|v| v as i64),
            "predictive_failures": predictive,
        },
    });
    if ssd {
        js["rotation_rate"] = json!(0);
    }
    let size = attrs["Raw size"].as_str().and_then(size_bytes_bin).or_else(|| basic["Size"].as_str().and_then(size_bytes_bin));
    if let Some(b) = size {
        js["user_capacity"] = json!({"bytes": b});
    }
    if let Some(t) = jnum(&state["Drive Temperature"]).map(|v| v as i64).filter(|t| *t > 0) {
        js["temperature"] = json!({"current": t});
    }
    js
}

/// storcli `/call show all J` (controllers, virtual drives) + `/call/eall/sall show all J`
/// (the disks) -> controllers. `win`: Windows disks, to find the disk of each virtual
/// drive (by its size: storcli does not name it).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn storcli_from(show: &Value, drives: &Value, win: &[(i64, String, u64, String)]) -> Vec<Controller> {
    let mut used: Vec<i64> = Vec::new();
    let mut out = Vec::new();
    for c in show["Controllers"].as_array().into_iter().flatten() {
        let rd = &c["Response Data"];
        if rd.is_null() {
            continue;
        }
        let idx = c["Command Status"]["Controller"].as_i64().unwrap_or(out.len() as i64);
        let name = jstr(&rd["Basics"]["Model"]).or_else(|| jstr(&rd["Product Name"])).unwrap_or_else(|| "MegaRAID".into());
        let logicals: Vec<Logical> = rd["VD LIST"].as_array().into_iter().flatten().map(|v| {
            let dgvd = jstr(&v["DG/VD"]).unwrap_or_default();
            let (dg, vd) = dgvd.split_once('/').unwrap_or((dgvd.as_str(), ""));
            let size = v["Size"].as_str().and_then(size_bytes_bin);
            // the Windows disk of the same size (within 1 %), each disk once
            let disk = size.and_then(|s| win.iter()
                .filter(|(n, m, _, bus)| !used.contains(n) && (tool_for(m) == Some("storcli") || bus == "RAID"))
                .filter(|(_, _, ws, _)| (*ws as f64 - s as f64).abs() <= s as f64 * 0.01)
                .map(|(n, ..)| *n).next());
            if let Some(n) = disk {
                used.push(n);
            }
            Logical {
                id: format!("c{idx}/v{vd}"),
                array: Some(dg.to_string()),
                level: jstr(&v["TYPE"]).map(|t| storcli_level(&t)),
                status: jstr(&v["State"]).map(|s| storcli_vd_state(&s)),
                disk_number: disk,
                name: jstr(&v["Name"]),
                ..Default::default()
            }
        }).collect();
        // the disks of this controller in the drives output: "Drive /c0/e32/s0" -> [basic]
        let mut members = Vec::new();
        for dc in drives["Controllers"].as_array().into_iter().flatten() {
            if dc["Command Status"]["Controller"].as_i64().unwrap_or(idx) != idx {
                continue;
            }
            let Some(map) = dc["Response Data"].as_object() else { continue };
            for (k, v) in map {
                let Some(drive) = k.strip_prefix("Drive ").filter(|d| !d.contains(' ')) else { continue };
                let basic = v.as_array().and_then(|a| a.first()).unwrap_or(v);
                let detail = &dc["Response Data"][format!("Drive {drive} - Detailed Information")];
                let state = ends(detail, " State");
                let attrs = ends(detail, " Device attributes");
                let bay = jstr(&basic["EID:Slt"]).unwrap_or_else(|| drive.to_string());
                let path = format!("storcli:{}", drive.trim_start_matches('/'));
                let dg = basic["DG"].as_i64().map(|d| d.to_string()).or_else(|| jstr(&basic["DG"]).filter(|d| d.chars().all(|c| c.is_ascii_digit())));
                members.push(Member {
                    js: Some(storcli_pd_json(&path, basic, state, attrs)),
                    serial: jstr(&attrs["SN"]),
                    status: jstr(&basic["State"]).map(|s| storcli_pd_state(&s)),
                    bay,
                    array: dg,
                    path,
                    ..Default::default()
                });
            }
        }
        members.sort_by(|a, b| a.path.cmp(&b.path));
        out.push(Controller {
            name,
            slot: Some(idx.to_string()),
            status: jstr(&rd["Status"]["Controller Status"]),
            logicals,
            members,
        });
    }
    out
}

/// Run storcli / perccli; None when not installed or it gave nothing.
#[cfg_attr(not(windows), allow(dead_code))]
fn storcli_controllers(win: &[(i64, String, u64, String)]) -> Option<Vec<Controller>> {
    let exe = find_storcli()?;
    let run = |args: &[&str]| {
        let mut cmd = Command::new(&exe);
        cmd.args(args);
        serde_json::from_str::<Value>(&run_capture(cmd, Duration::from_secs(180)).1).unwrap_or(Value::Null)
    };
    let show = run(&["/call", "show", "all", "J"]);
    let mut drives = run(&["/call/eall/sall", "show", "all", "J"]);
    // controllers without enclosures name their disks /cN/sM
    let has_drives = |d: &Value| d["Controllers"].as_array().into_iter().flatten()
        .any(|c| c["Response Data"].as_object().is_some_and(|o| o.keys().any(|k| k.starts_with("Drive /"))));
    if !has_drives(&drives) {
        drives = run(&["/call/sall", "show", "all", "J"]);
    }
    let list = storcli_from(&show, &drives, win);
    (!list.is_empty()).then_some(list)
}

// ------------------------------------------------------------------ smartctl --scan-open

/// -d types of disks behind RAID controllers.
#[cfg_attr(not(windows), allow(dead_code))]
const RAID_TYPES: &[&str] = &["megaraid", "3ware", "areca", "aacraid", "cciss", "sssraid", "hpt", "jmb39x", "jms56x"];

/// RAID disks smartctl finds by itself: (device, -d type).
#[cfg_attr(not(windows), allow(dead_code))]
fn scan_open_raid(smartctl: &Path) -> Vec<(String, String)> {
    let mut cmd = Command::new(smartctl);
    cmd.args(["--scan-open", "-j"]);
    let js: Value = serde_json::from_str(&run_capture(cmd, Duration::from_secs(120)).1).unwrap_or(Value::Null);
    js["devices"].as_array().into_iter().flatten().filter_map(|d| {
        let name = d["name"].as_str()?.to_string();
        let t = d["type"].as_str()?.to_string();
        RAID_TYPES.iter().any(|p| t.starts_with(p)).then_some((name, t))
    }).collect()
}

#[cfg_attr(not(windows), allow(dead_code))]
fn type_label(t: &str) -> &'static str {
    match t.split(',').next().unwrap_or("") {
        "megaraid" => "MegaRAID",
        "3ware" => "3ware",
        "areca" => "Areca",
        "aacraid" => "Adaptec",
        "cciss" => "Smart Array",
        "sssraid" => "3SNIC",
        "hpt" => "HighPoint",
        "jmb39x" => "JMicron JMB39x",
        "jms56x" => "JMicron JMS56x",
        _ => "RAID",
    }
}

// ------------------------------------------------------------------ scan

/// Windows: HPE (ssacli), MegaRAID / PERC (storcli, perccli), and the RAID disks smartctl
/// finds itself (Areca, Adaptec, JMicron). None: a tool failed this time (keep what is known).
#[cfg(windows)]
pub fn scan(inp: &Input) -> Option<Scan> {
    let mut out = Vec::new();
    let mut missing = Vec::new();
    let mut failed = false;
    let need = |tool: &str| inp.win.iter().any(|(_, m, _, _)| tool_for(m) == Some(tool));
    match ssacli_controllers() {
        Some(c) => out.extend(c),
        None if find_ssacli().is_some() => failed = need("ssacli"),
        None if need("ssacli") => missing.push("ssacli"),
        None => {}
    }
    match storcli_controllers(&inp.win) {
        Some(c) => out.extend(c),
        None if find_storcli().is_some() => failed |= need("storcli"),
        None if need("storcli") => missing.push("storcli"),
        None => {}
    }
    // only with a RAID disk in sight: --scan-open sends every disk an IDENTIFY
    if inp.win.iter().any(|(_, m, _, bus)| bus == "RAID" || is_logical_model(m)) {
        let mut groups: Vec<(String, Controller)> = Vec::new();
        for (name, t) in scan_open_raid(&inp.smartctl) {
            let label = type_label(&t);
            let m = Member { path: format!("{name}{SEP}{t}"), dev_type: Some(t.clone()), bay: t.clone(), ..Default::default() };
            match groups.iter_mut().find(|(n, _)| *n == name) {
                Some((_, c)) => c.members.push(m),
                None => groups.push((name.clone(), Controller { name: label.to_string(), members: vec![m], ..Default::default() })),
            }
        }
        out.extend(groups.into_iter().map(|g| g.1));
    }
    if failed && out.is_empty() {
        return None;
    }
    Some(Scan { controllers: out, tools_missing: missing })
}

/// Linux: hardware RAID controllers (smartctl reaches their disks), md arrays, ZFS pools.
#[cfg(target_os = "linux")]
pub fn scan(inp: &Input) -> Option<Scan> {
    let mut out = hw_controllers(inp);
    out.extend(md_arrays());
    out.extend(zfs_pools());
    Some(Scan { controllers: out, tools_missing: Vec::new() })
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn scan(_inp: &Input) -> Option<Scan> {
    Some(Scan::default())
}

// ------------------------------------------------------------------ Linux: hardware RAID

/// Drivers of RAID controllers / HBAs that can hide disks.
#[cfg(target_os = "linux")]
const RAID_DRIVERS: &[&str] = &["hpsa", "megaraid_sas", "3w-9xxx", "3w-sas", "3w-xxxx", "arcmsr", "aacraid", "smartpqi", "mpt3sas", "mpt2sas", "mptsas"];

#[cfg(target_os = "linux")]
fn read_trim(p: impl AsRef<Path>) -> String {
    std::fs::read_to_string(p).map(|s| s.trim().to_string()).unwrap_or_default()
}

/// SCSI host number of a sysfs device link (…/host0/target0:1:0/0:1:0:0 -> 0).
#[cfg(target_os = "linux")]
fn host_of(link: impl AsRef<Path>) -> Option<u32> {
    let dev = std::fs::canonicalize(link).ok()?;
    dev.file_name()?.to_str()?.split(':').next()?.parse().ok()
}

#[cfg(target_os = "linux")]
fn scsi_hosts() -> BTreeMap<u32, String> {
    let mut out = BTreeMap::new();
    for e in std::fs::read_dir("/sys/class/scsi_host").into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if let Some(h) = n.strip_prefix("host").and_then(|h| h.parse().ok()) {
            out.insert(h, read_trim(e.path().join("proc_name")));
        }
    }
    out
}

/// The controller's own SCSI device (type 12, "RAID") names its model: "P440ar".
#[cfg(target_os = "linux")]
fn controller_model(host: u32) -> Option<String> {
    for e in std::fs::read_dir("/sys/bus/scsi/devices").ok()?.flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if n.starts_with(&format!("{host}:")) && read_trim(e.path().join("type")) == "12" {
            let m = read_trim(e.path().join("model"));
            if !m.is_empty() {
                return Some(m);
            }
        }
    }
    None
}

/// SCSI generic devices of a host: (/dev/sgN, hidden disk?). A hidden disk is a disk
/// (type 0) without a block device: the driver keeps it from the OS (no_uld_attach).
#[cfg(target_os = "linux")]
fn sg_devices(host: u32) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir("/sys/class/scsi_generic").into_iter().flatten().flatten() {
        let dev = e.path().join("device");
        if host_of(&dev) != Some(host) {
            continue;
        }
        let hidden = read_trim(dev.join("type")) == "0" && !dev.join("block").exists();
        out.push((format!("/dev/{}", e.file_name().to_string_lossy()), hidden));
    }
    out.sort();
    out
}

/// smartctl -i through `dev`: Some(serial) when a disk answered.
#[cfg(target_os = "linux")]
fn identify(smartctl: &Path, dev: &str, dev_type: Option<&str>) -> Option<Option<String>> {
    let mut cmd = Command::new(smartctl);
    cmd.args(["-j", "-i"]);
    if let Some(t) = dev_type {
        cmd.args(["-d", t]);
    }
    cmd.arg(dev);
    let js: Value = serde_json::from_str(&run_capture(cmd, Duration::from_secs(20)).1).unwrap_or(Value::Null);
    let text = |k: &str| js.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let serial = text("serial_number");
    (serial.is_some() || text("model_name").is_some() || text("scsi_product").is_some()).then_some(serial)
}

/// The disks smartctl reaches through `dev` with each of `types`, stopping after `gap`
/// empty ones in a row: (-d type, serial).
#[cfg(target_os = "linux")]
fn probe(smartctl: &Path, dev: &str, types: impl Iterator<Item = String>, gap: u32) -> Vec<(String, Option<String>)> {
    let mut found: Vec<(String, Option<String>)> = Vec::new();
    let mut misses = 0;
    for t in types {
        match identify(smartctl, dev, Some(&t)) {
            Some(serial) => {
                // a controller that answers any index with the same disk: stop
                if serial.is_some() && found.iter().any(|(_, s)| *s == serial) {
                    break;
                }
                found.push((t, serial));
                misses = 0;
            }
            None => {
                misses += 1;
                if misses >= gap {
                    break;
                }
            }
        }
    }
    found
}

#[cfg(target_os = "linux")]
fn hw_controllers(inp: &Input) -> Vec<Controller> {
    let hosts = scsi_hosts();
    let raid_host = |h: &u32| hosts.get(h).is_some_and(|d| RAID_DRIVERS.contains(&d.as_str()));
    // the logical drives the OS lists, per controller
    let mut logicals: BTreeMap<u32, Vec<Logical>> = BTreeMap::new();
    let mut models: BTreeMap<u32, String> = BTreeMap::new();
    for dev in &inp.paths {
        let name = dev.trim_start_matches("/dev/");
        let Some(host) = host_of(format!("/sys/block/{name}/device")).filter(raid_host) else { continue };
        let level = Some(read_trim(format!("/sys/block/{name}/device/raid_level"))).filter(|s| !s.is_empty() && s != "N/A");
        let model = format!("{} {}", read_trim(format!("/sys/block/{name}/device/vendor")), read_trim(format!("/sys/block/{name}/device/model")));
        if level.is_none() && !is_logical_model(&model) {
            continue; // a disk the controller passes through as it is (HBA / JBOD): read as usual
        }
        models.entry(host).or_insert_with(|| model.trim().to_string());
        logicals.entry(host).or_default().push(Logical { id: name.to_string(), level, dev: Some(dev.clone()), ..Default::default() });
    }
    let ssa = if hosts.values().any(|d| d == "hpsa") { ssacli_controllers().unwrap_or_default() } else { Vec::new() };
    let mut twa_done = false;
    let mut serials: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for (&host, driver) in hosts.iter().filter(|(h, _)| raid_host(h)) {
        let mut lg = logicals.remove(&host).unwrap_or_default();
        lg.sort_by(|a, b| a.id.cmp(&b.id));
        let via = lg.first().and_then(|l| l.dev.clone());
        let sm = inp.smartctl.as_path();
        let mut found: Vec<(String, String, Option<String>)> = Vec::new(); // (device, -d type, serial)
        let mut add = |dev: &str, list: Vec<(String, Option<String>)>| found.extend(list.into_iter().map(|(t, s)| (dev.to_string(), t, s)));
        match driver.as_str() {
            "hpsa" => if let Some(v) = &via {
                add(v, probe(sm, v, (0..128).map(|n| format!("cciss,{n}")), 8));
            },
            // device ids are not counted from 0: look further
            "megaraid_sas" => if let Some(v) = &via {
                add(v, probe(sm, v, (0..256).map(|n| format!("megaraid,{n}")), 64));
            },
            "3w-9xxx" | "3w-sas" | "3w-xxxx" if !twa_done => {
                twa_done = true;
                for node in ["twa", "twl", "twe"].iter().flat_map(|p| (0..4).map(move |i| format!("/dev/{p}{i}"))) {
                    if Path::new(&node).exists() {
                        add(&node, probe(sm, &node, (0..128).map(|n| format!("3ware,{n}")), 16));
                    }
                }
            }
            "arcmsr" => {
                for (sg, _) in sg_devices(host) {
                    let list = probe(sm, &sg, (1..=24).map(|n| format!("areca,{n}")), 24);
                    if !list.is_empty() {
                        add(&sg, list);
                        break;
                    }
                }
            }
            "aacraid" => if let Some(v) = &via {
                add(v, probe(sm, v, (0..32).map(|id| format!("aacraid,{host},0,{id}")), 32));
            },
            _ => {}
        }
        let mut members: Vec<Member> = Vec::new();
        for (dev, t, serial) in found {
            if serial.as_ref().is_some_and(|s| !serials.insert(s.clone())) {
                continue;
            }
            members.push(Member { path: format!("{dev}{SEP}{t}"), dev_type: Some(t.clone()), serial, bay: t, ..Default::default() });
        }
        // disks the driver keeps hidden, through their SCSI generic device
        for (sg, hidden) in sg_devices(host) {
            if !hidden {
                continue;
            }
            if let Some(serial) = identify(sm, &sg, None) {
                if serial.as_ref().is_some_and(|s| !serials.insert(s.clone())) {
                    continue;
                }
                members.push(Member { path: sg.clone(), serial, bay: sg.trim_start_matches("/dev/").to_string(), ..Default::default() });
            }
        }
        if lg.is_empty() && members.is_empty() {
            continue;
        }
        let mut name = match (controller_model(host), driver.as_str()) {
            (Some(m), "hpsa" | "smartpqi") => format!("Smart Array {m}"),
            (Some(m), _) => m,
            (None, d) => models.get(&host).cloned().filter(|m| !m.is_empty() && !m.to_uppercase().contains("LOGICAL VOLUME"))
                .unwrap_or_else(|| match d {
                    "hpsa" | "smartpqi" => "Smart Array".into(),
                    "megaraid_sas" => "MegaRAID".into(),
                    "arcmsr" => "Areca".into(),
                    "aacraid" => "Adaptec".into(),
                    d if d.starts_with("3w") => "3ware".into(),
                    d => d.to_string(),
                }),
        };
        let (mut slot, mut status) = (None, None);
        // ssacli, when installed, knows which array a disk and a logical drive are in
        if let Some(c) = ssa.iter().find(|c| c.logicals.iter().any(|l| lg.iter().any(|x| x.dev.is_some() && x.dev == l.dev))) {
            name = c.name.clone();
            slot = c.slot.clone();
            status = c.status.clone();
            for l in lg.iter_mut() {
                if let Some(s) = c.logicals.iter().find(|x| x.dev.is_some() && x.dev == l.dev) {
                    l.array = s.array.clone();
                    l.status = s.status.clone();
                    l.level = s.level.clone().or(l.level.take());
                }
            }
            let norm = |s: &str| s.trim().to_uppercase();
            for m in members.iter_mut() {
                if let Some(pd) = c.members.iter().find(|p| p.serial.is_some() && p.serial.as_deref().map(norm) == m.serial.as_deref().map(norm)) {
                    m.bay = pd.bay.clone();
                    m.array = pd.array.clone();
                    m.status = pd.status.clone();
                }
            }
        }
        out.push(Controller { name, slot, status, logicals: lg, members });
    }
    out
}

// ------------------------------------------------------------------ Linux: md and ZFS

/// The disk a partition is on ("sda1" -> "sda", "nvme0n1p2" -> "nvme0n1").
#[cfg(target_os = "linux")]
fn disk_of(block: &str) -> String {
    let p = std::fs::canonicalize(format!("/sys/class/block/{block}")).ok();
    match p {
        Some(p) if p.join("partition").exists() => p.parent().and_then(|x| x.file_name()).map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| block.to_string()),
        _ => block.to_string(),
    }
}

/// "raid1" -> "RAID 1", "linear" -> "Linear"
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn md_level(l: &str) -> String {
    match l.trim().strip_prefix("raid") {
        Some(n) => format!("RAID {n}"),
        None => {
            let mut c = l.trim().chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }
    }
}

/// Linux software RAID: /sys/block/mdN/md (level, degraded, sync_action, members).
#[cfg(target_os = "linux")]
fn md_arrays() -> Option<Controller> {
    let mut c = Controller { name: "Linux software RAID (md)".into(), ..Default::default() };
    let mut names: Vec<String> = std::fs::read_dir("/sys/block").ok()?.flatten()
        .map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.starts_with("md")).collect();
    names.sort();
    for name in names {
        let md = PathBuf::from(format!("/sys/block/{name}/md"));
        let level = read_trim(md.join("level"));
        let state = read_trim(md.join("array_state"));
        if level.is_empty() || matches!(state.as_str(), "inactive" | "clear" | "") || level == "container" {
            continue;
        }
        let degraded: u32 = read_trim(md.join("degraded")).parse().unwrap_or(0);
        let sync = read_trim(md.join("sync_action"));
        let mut faulty = false;
        for e in std::fs::read_dir(&md).into_iter().flatten().flatten() {
            let f = e.file_name().to_string_lossy().to_string();
            let Some(part) = f.strip_prefix("dev-") else { continue };
            let st = read_trim(e.path().join("state"));
            let status = if st.contains("faulty") {
                faulty = true;
                "Failed"
            } else if st.contains("spare") {
                "Spare"
            } else {
                "OK"
            };
            let block = std::fs::canonicalize(e.path().join("block")).ok()
                .and_then(|p| p.file_name().map(|x| x.to_string_lossy().to_string())).unwrap_or_else(|| part.to_string());
            c.members.push(Member {
                path: format!("/dev/{}", disk_of(&block)), bay: block, array: Some(name.clone()),
                status: Some(status.into()), existing: true, ..Default::default()
            });
        }
        let status = if degraded > 0 || faulty {
            "Degraded"
        } else if matches!(sync.as_str(), "recover" | "resync" | "reshape") {
            "Rebuilding"
        } else {
            "OK"
        };
        c.logicals.push(Logical {
            id: name.clone(), name: Some(name.clone()), array: Some(name.clone()), level: Some(md_level(&level)),
            status: Some(status.into()), dev: Some(format!("/dev/{name}")), virtual_volume: true, ..Default::default()
        });
    }
    (!c.logicals.is_empty()).then_some(c)
}

/// One pool of `zpool status -P`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[derive(Debug, Default, PartialEq)]
pub struct Pool {
    pub name: String,
    pub state: String,
    /// vdev groups: "mirror", "raidz1", ...
    pub vdevs: Vec<String>,
    /// (device path, state, read / write / checksum errors); spares have state "AVAIL"
    pub devs: Vec<(String, String, [u64; 3])>,
}

/// Parse `zpool status -P`. Cache and log devices are left out (not part of the data).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn parse_zpool(text: &str) -> Vec<Pool> {
    let mut out: Vec<Pool> = Vec::new();
    let mut in_config = false;
    let mut skip = false;
    for line in text.lines() {
        let t = line.trim();
        if let Some(n) = t.strip_prefix("pool:") {
            out.push(Pool { name: n.trim().to_string(), ..Default::default() });
            in_config = false;
            continue;
        }
        let Some(p) = out.last_mut() else { continue };
        if let Some(s) = t.strip_prefix("state:") {
            p.state = s.trim().to_string();
            continue;
        }
        if t.starts_with("config:") {
            in_config = true;
            skip = false;
            continue;
        }
        if t.starts_with("errors:") {
            in_config = false;
            continue;
        }
        if !in_config || t.is_empty() || t.starts_with("NAME") {
            continue;
        }
        let w: Vec<&str> = t.split_whitespace().collect();
        match w[0] {
            "logs" | "cache" => {
                skip = true;
                continue;
            }
            "spares" | "special" | "dedup" => {
                skip = false;
                continue;
            }
            _ => {}
        }
        if skip || w[0] == p.name {
            continue;
        }
        if w[0].starts_with('/') {
            let n = |i: usize| w.get(i).and_then(|v| v.parse().ok()).unwrap_or(0);
            p.devs.push((w[0].to_string(), w.get(1).unwrap_or(&"").to_string(), [n(2), n(3), n(4)]));
        } else {
            let kind = w[0].rsplit_once('-').map(|x| x.0).unwrap_or(w[0]);
            if kind.starts_with("mirror") || kind.starts_with("raidz") || kind.starts_with("draid") {
                let kind = if kind == "raidz" { "raidz1" } else { kind };
                p.vdevs.push(kind.to_string());
            }
        }
    }
    out
}

/// "ZFS mirror", "ZFS raidz2", "ZFS stripe"
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn zfs_level(vdevs: &[String]) -> String {
    let mut kinds: Vec<&str> = vdevs.iter().map(String::as_str).collect();
    kinds.dedup();
    if kinds.is_empty() {
        "ZFS stripe".into()
    } else {
        format!("ZFS {}", kinds.join(" + "))
    }
}

#[cfg(target_os = "linux")]
fn zfs_pools() -> Option<Controller> {
    let exe = find_tool(&["usr/sbin", "sbin", "usr/bin", "usr/local/sbin"], &["zpool"])?;
    let mut cmd = Command::new(exe);
    cmd.args(["status", "-P"]);
    let pools = parse_zpool(&run_capture(cmd, Duration::from_secs(60)).1);
    let mut c = Controller { name: "ZFS".into(), ..Default::default() };
    for p in pools {
        for (dev, state, err) in &p.devs {
            // /dev/disk/by-id/ata-...-part1 -> sda1 -> /dev/sda (a missing disk has no link)
            let Some(block) = std::fs::canonicalize(dev).ok().and_then(|x| x.file_name().map(|f| f.to_string_lossy().to_string())) else { continue };
            let status = if state == "AVAIL" || state == "INUSE" {
                "Spare".to_string()
            } else if state != "ONLINE" {
                state.clone()
            } else if err.iter().any(|e| *e > 0) {
                format!("{} / {} / {} read / write / checksum errors", err[0], err[1], err[2])
            } else {
                "OK".into()
            };
            c.members.push(Member {
                path: format!("/dev/{}", disk_of(&block)), bay: block, array: Some(p.name.clone()),
                status: Some(status), existing: true, ..Default::default()
            });
        }
        c.logicals.push(Logical {
            id: p.name.clone(), name: Some(p.name.clone()), array: Some(p.name.clone()), level: Some(zfs_level(&p.vdevs)),
            status: Some(if p.state == "ONLINE" { "OK".into() } else { p.state.clone() }),
            dev: Some(format!("zfs:{}", p.name)), virtual_volume: true, ..Default::default()
        });
    }
    (!c.logicals.is_empty()).then_some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DETAIL: &str = "
Smart Array P440ar in Slot 0 (Embedded)
   Bus Interface: PCI
   Slot: 0
   Serial Number: PDNLH0BRH8D1QS
   Controller Status: OK
   Controller Mode: RAID

   Port Name: 1I
         Port ID: 0
         Port Mode: RAID

   Internal Drive Cage at Port 1I, Box 1, OK
      Power Supply Status: Not Redundant
      Drive Bays: 4
      Physical Drives
         physicaldrive 1I:1:1 (port 1I:box 1:bay 1, SAS HDD, 600 GB, OK)

   Array: A
      Interface Type: SAS
      Array Type: Data
      Status: OK

      Logical Drive: 1
         Size: 1.1 TB
         Fault Tolerance: 0
         Status: OK
         Disk Name: \\\\.\\PHYSICALDRIVE1
         Mount Points: D:\\ 1.1 TB Partition Number 2

      physicaldrive 1I:1:1
         Port: 1I
         Box: 1
         Bay: 1
         Status: OK
         Drive Type: Data Drive
         Interface Type: SAS
         Size: 600 GB
         Rotational Speed: 10000
         Firmware Revision: HPD7
         Serial Number: S0M2ABCD
         Model: HP      EG0600FBVFP
         Current Temperature (C): 31
         Maximum Temperature (C): 41

      physicaldrive 1I:1:2
         Status: Predictive Failure
         Interface Type: Solid State SATA
         Size: 480 GB
         Serial Number: BTWL1234
         Model: ATA     MK000480GWEZH
         Current Temperature (C): 28
         Usage remaining: 97.80%
         Power On Hours: 26303

   Unassigned

      physicaldrive 2I:1:5
         Status: OK
         Interface Type: SATA
         Size: 2 TB
         Rotational Speed: 7200
         Serial Number: ZDH0SPARE
         Model: ATA     MB2000GCWDA

   SEP (Vendor ID PMCSIERA, Model SRCv8x6G) 380
      Device Number: 380
";

    #[test]
    fn parses_ssacli_config_detail() {
        let list = parse_ssacli(DETAIL);
        assert_eq!(list.len(), 1);
        let c = &list[0];
        assert_eq!(c.props.get("Controller Status").map(String::as_str), Some("OK"));
        assert_eq!(c.lds.len(), 1);
        assert_eq!(c.lds[0].array.as_deref(), Some("A"));
        // the cage's short listing of 1I:1:1 is not a second disk
        let ids: Vec<&str> = c.pds.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["1I:1:1", "1I:1:2", "2I:1:5"]);
        assert_eq!(c.pds[0].props.get("Serial Number").map(String::as_str), Some("S0M2ABCD"));
        assert_eq!(c.pds[2].array, None);

        let ctrls = controllers_from(&list);
        let k = &ctrls[0];
        assert_eq!(k.name, "Smart Array P440ar");
        assert_eq!(k.short(), "P440ar");
        assert_eq!(k.slot.as_deref(), Some("0"));
        assert_eq!(k.logicals[0].level.as_deref(), Some("RAID 0"));
        assert_eq!(k.logicals[0].disk_number, Some(1));
        let members: Vec<&str> = k.members_of(&k.logicals[0]).iter().map(|m| m.bay.as_str()).collect();
        assert_eq!(members, ["1I:1:1", "1I:1:2"]);
        assert_eq!(k.members[0].path, "hpssa:0:1I:1:1");

        let hdd = k.members[0].js.as_ref().unwrap();
        assert_eq!(hdd["model_name"], "HP EG0600FBVFP");
        assert_eq!(hdd["device"]["protocol"], "SCSI");
        assert_eq!(hdd["rotation_rate"], 10000);
        assert_eq!(hdd["user_capacity"]["bytes"], 600_000_000_000u64);
        assert_eq!(hdd["temperature"]["current"], 31);
        assert_eq!(hdd["smart_status"]["passed"], true);

        let ssd = k.members[1].js.as_ref().unwrap();
        assert_eq!(ssd["device"]["protocol"], "ATA");
        assert_eq!(ssd["rotation_rate"], 0);
        assert_eq!(ssd["smart_status"]["passed"], false);
        assert_eq!(ssd["disk_guardian"]["life_remaining"], 97);
        assert_eq!(ssd["power_on_time"]["hours"], 26303);
    }

    #[test]
    fn member_paths_give_the_logical_drive_to_smartctl() {
        assert_eq!(smart_dev("/dev/sda#cciss,3"), "/dev/sda");
        assert_eq!(smart_dev("/dev/sdb"), "/dev/sdb");
        assert!(is_logical_model("HP LOGICAL VOLUME"));
        assert_eq!(size_bytes("1.2 TB"), Some(1_200_000_000_000));
        assert_eq!(raid_level("1+0"), "RAID 1+0");
    }

    #[test]
    fn logical_drive_models_and_their_tools() {
        assert_eq!(tool_for("HP LOGICAL VOLUME"), Some("ssacli"));
        assert_eq!(tool_for("DELL PERC H730P Mini"), Some("storcli"));
        assert_eq!(tool_for("AVAGO MR9361-8i"), Some("storcli"));
        assert_eq!(tool_for("Samsung SSD 990 EVO"), None);
        assert!(is_logical_model("Areca ARC-1880-VOL#00"));
        assert!(!is_logical_model("ST4000NM0035-1V4107"));
        assert_eq!(md_level("raid10"), "RAID 10");
        assert_eq!(md_level("linear"), "Linear");
    }

    #[test]
    fn parses_storcli_json() {
        let show = json!({"Controllers": [{
            "Command Status": {"Controller": 0, "Status": "Success"},
            "Response Data": {
                "Basics": {"Controller": 0, "Model": "PERC H730P Mini"},
                "Status": {"Controller Status": "Optimal"},
                "VD LIST": [{"DG/VD": "0/0", "TYPE": "RAID1", "State": "Dgrd", "Size": "558.375 GB", "Name": ""}]
            }
        }]});
        let drives = json!({"Controllers": [{
            "Command Status": {"Controller": 0, "Status": "Success"},
            "Response Data": {
                "Drive /c0/e32/s0": [{"EID:Slt": "32:0", "DID": 0, "State": "Onln", "DG": 0, "Size": "558.375 GB", "Intf": "SAS", "Med": "HDD", "Model": "ST600MM0088     "}],
                "Drive /c0/e32/s0 - Detailed Information": {
                    "Drive /c0/e32/s0 State": {"Media Error Count": 3, "Other Error Count": 0, "Drive Temperature": "  33C (91.40 F)",
                        "Predictive Failure Count": 0, "S.M.A.R.T alert flagged by drive": "No"},
                    "Drive /c0/e32/s0 Device attributes": {"SN": "W0K1ABCD", "Manufacturer Id": "SEAGATE ", "Model Number": "ST600MM0088     ",
                        "Firmware Revision": "N004    ", "Raw size": "558.911 GB [0x45dd2fb0 Sectors]"}
                },
                "Drive /c0/e32/s1": [{"EID:Slt": "32:1", "DID": 1, "State": "Failed", "DG": 0, "Size": "558.375 GB", "Intf": "SATA", "Med": "SSD", "Model": "MZ7LH480"}],
                "Drive /c0/e32/s1 - Detailed Information": {
                    "Drive /c0/e32/s1 State": {"S.M.A.R.T alert flagged by drive": "Yes", "Drive Temperature": "N/A"},
                    "Drive /c0/e32/s1 Device attributes": {"SN": "S4XXX", "Manufacturer Id": "ATA     ", "Model Number": "SAMSUNG MZ7LH480"}
                }
            }
        }]});
        let win = vec![(0, "Samsung SSD".to_string(), 2_000_000_000_000u64, "NVMe".to_string()),
            (1, "DELL PERC H730P Mini SCSI Disk Device".to_string(), 599_550_590_976u64, "RAID".to_string())];
        let c = &storcli_from(&show, &drives, &win)[0];
        assert_eq!(c.name, "PERC H730P Mini");
        assert_eq!(c.short(), "PERC H730P Mini");
        let l = &c.logicals[0];
        assert_eq!((l.level.as_deref(), l.status.as_deref(), l.disk_number), (Some("RAID 1"), Some("Degraded"), Some(1)));
        assert_eq!(c.members_of(l).len(), 2);
        let hdd = c.members[0].js.as_ref().unwrap();
        assert_eq!(hdd["model_name"], "SEAGATE ST600MM0088");
        assert_eq!(hdd["serial_number"], "W0K1ABCD");
        assert_eq!(hdd["temperature"]["current"], 33);
        assert_eq!(hdd["disk_guardian"]["media_errors"], 3);
        assert_eq!(hdd["disk_guardian"]["media"], "hdd");
        assert_eq!(hdd["smart_status"]["passed"], true);
        let ssd = c.members[1].js.as_ref().unwrap();
        assert_eq!(ssd["device"]["protocol"], "ATA");
        assert_eq!(ssd["model_name"], "SAMSUNG MZ7LH480");
        assert_eq!(ssd["smart_status"]["passed"], false);
        assert_eq!(c.members[1].status.as_deref(), Some("Failed"));
    }

    #[test]
    fn parses_zpool_status() {
        let text = "  pool: tank
 state: DEGRADED
status: One or more devices are faulted.
config:

	NAME                                        STATE     READ WRITE CKSUM
	tank                                        DEGRADED     0     0     0
	  raidz2-0                                  DEGRADED     0     0     0
	    /dev/disk/by-id/ata-WDC_WD40-part1      ONLINE       0     0     0
	    /dev/sdb1                               FAULTED      3     0     0  too many errors
	    /dev/sdc1                               ONLINE       0     0     2
	logs
	  /dev/nvme0n1p4                            ONLINE       0     0     0
	spares
	  /dev/sdd1                                 AVAIL

errors: No known data errors

  pool: rpool
 state: ONLINE
config:

	NAME           STATE     READ WRITE CKSUM
	rpool          ONLINE       0     0     0
	  /dev/sda3    ONLINE       0     0     0

errors: No known data errors
";
        let p = parse_zpool(text);
        assert_eq!(p.len(), 2);
        assert_eq!((p[0].name.as_str(), p[0].state.as_str()), ("tank", "DEGRADED"));
        assert_eq!(zfs_level(&p[0].vdevs), "ZFS raidz2");
        let devs: Vec<&str> = p[0].devs.iter().map(|d| d.0.as_str()).collect();
        assert_eq!(devs, ["/dev/disk/by-id/ata-WDC_WD40-part1", "/dev/sdb1", "/dev/sdc1", "/dev/sdd1"]);
        assert_eq!(p[0].devs[1].1, "FAULTED");
        assert_eq!(p[0].devs[2].2, [0, 0, 2]);
        assert_eq!(p[0].devs[3].1, "AVAIL");
        assert_eq!(zfs_level(&p[1].vdevs), "ZFS stripe");
    }
}
