//! Long-term SMART history: one file per disk with one JSON object per line. A line is added
//! once a day, and right away when an error counter changes. Lines are only ever added, so
//! a crash cannot damage what is already there. About 0.5 KB per disk and day.
//!
//! {"t": unix time, "d": "2026-12-23", "ok": SMART status, "poh": hours, "written": bytes,
//!  "temp": [min, max] of the last 24 h,
//!  "used": SSD wear in percent (ATA, from 1.10 on), "ata": {id: [value, raw]} | "nvme": {field: number} | "scsi": {field: number}}

use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

/// lines per disk and day at most (a dying disk may change its counters all the time)
const MAX_PER_DAY: u32 = 24;
/// a larger file loses its older half (many years)
const MAX_FILE: u64 = 8 << 20;
/// ATA attributes that count errors: a change is worth a line of its own
const ATA_ERRORS: &[u64] = &[5, 10, 184, 187, 196, 197, 198, 199];
const NVME_FIELDS: &[&str] = &[
    "critical_warning", "available_spare", "available_spare_threshold", "percentage_used", "data_units_read", "data_units_written",
    "power_cycles", "unsafe_shutdowns", "media_errors", "num_err_log_entries", "warning_temp_time", "critical_comp_time",
];
const NVME_ERRORS: &[&str] = &["critical_warning", "available_spare", "media_errors"];

struct Last {
    since: u64,
    day: String,
    errors: Value,
    today: u32,
}

pub struct SmartLog {
    dir: PathBuf,
    /// where the app reads the files, when `dir` is closed to normal users (Linux)
    public: Option<PathBuf>,
    last: HashMap<String, Option<Last>>,
}

impl SmartLog {
    pub fn new(dir: PathBuf, public: PathBuf) -> SmartLog {
        SmartLog { public: (public != dir).then_some(public), dir, last: HashMap::new() }
    }

    fn file(&self, key: &str) -> PathBuf {
        SmartLog::file_in(&self.dir, key)
    }

    /// The disk key (its serial number) as a file name; two keys never share one.
    pub fn file_in(dir: &Path, key: &str) -> PathBuf {
        let safe: String = key.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).take(80).collect();
        let name = if safe == key { safe } else {
            // FNV-1a: must stay the same in every version
            let h = key.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3));
            format!("{safe}~{h:016x}")
        };
        dir.join(format!("{name}.jsonl"))
    }

    /// Copies the history of a disk to where the app can read it.
    fn publish(&self, key: &str) {
        let Some(public) = &self.public else { return };
        let (from, to) = (self.file(key), SmartLog::file_in(public, key));
        let tmp = to.with_extension("tmp");
        let _ = fs::create_dir_all(public);
        if fs::copy(&from, &tmp).is_ok() {
            let _ = fs::rename(&tmp, &to);
        }
    }

    fn load(&mut self, key: &str) -> &mut Option<Last> {
        let path = self.file(key);
        self.last.entry(key.to_string()).or_insert_with(|| {
            let mut last: Option<Last> = None;
            for v in BufReader::new(fs::File::open(path).ok()?).lines().map_while(Result::ok).filter_map(|l| serde_json::from_str::<Value>(&l).ok()) {
                let (Some(t), Some(day)) = (v["t"].as_u64(), v["d"].as_str()) else { continue };
                let same = last.as_ref().is_some_and(|l| l.day == day);
                last = Some(Last {
                    since: last.as_ref().map_or(t, |l| l.since),
                    today: if same { last.as_ref().map_or(1, |l| l.today + 1) } else { 1 },
                    day: day.to_string(),
                    errors: errors(&v),
                });
            }
            last
        })
    }

    /// When the history of this disk starts (unix time).
    pub fn since(&self, key: &str) -> Option<u64> {
        self.last.get(key)?.as_ref().map(|l| l.since)
    }

    /// Takes a SMART reading; true when a line was added.
    pub fn note(&mut self, key: &str, js: &Value, t: u64, day: &str, usage: (Option<u64>, Option<u64>), temp: (Option<i64>, Option<i64>)) -> bool {
        let Some(mut v) = reading(js) else { return false };
        let errs = errors(&v);
        let path = self.file(key);
        if !self.last.contains_key(key) {
            self.publish(key); // the service has just started
        }
        let last = self.load(key);
        let mut today = 1;
        if let Some(l) = last.as_ref().filter(|l| l.day == day) {
            if l.errors == errs || l.today >= MAX_PER_DAY {
                return false;
            }
            today = l.today + 1;
        }
        v["t"] = json!(t);
        v["d"] = json!(day);
        if let Some(h) = usage.0 {
            v["poh"] = json!(h);
        }
        if let Some(w) = usage.1 {
            v["written"] = json!(w);
        }
        if let (Some(a), Some(b)) = temp {
            v["temp"] = json!([a, b]);
        }
        let since = last.as_ref().map_or(t, |l| l.since);
        let _ = fs::create_dir_all(&self.dir);
        shrink(&path);
        // one write per line; the line break first ends a line that was cut off by a crash
        let cut = fs::read(&path).is_ok_and(|b| b.last().is_some_and(|c| *c != b'\n'));
        let line = format!("{}{v}\n", if cut { "\n" } else { "" });
        let ok = fs::OpenOptions::new().create(true).append(true).open(&path).and_then(|mut f| f.write_all(line.as_bytes())).is_ok();
        if ok {
            self.last.insert(key.to_string(), Some(Last { since, day: day.to_string(), errors: errs, today }));
            self.publish(key);
        }
        ok
    }
}

/// The history of a disk as the app reads it: the lines of its file.
pub fn read(dir: &Path, key: &str) -> std::io::Result<String> {
    fs::read(SmartLog::file_in(dir, key)).map(|b| String::from_utf8_lossy(&b).into_owned())
}

fn shrink(path: &Path) {
    if fs::metadata(path).map_or(true, |m| m.len() <= MAX_FILE) {
        return;
    }
    let Ok(text) = fs::read_to_string(path) else { return };
    let Some(cut) = text.get(text.len() / 2..).and_then(|h| h.find('\n')).map(|i| text.len() / 2 + i + 1) else { return };
    let tmp = path.with_extension("tmp");
    if fs::write(&tmp, &text[cut..]).is_ok() {
        let _ = fs::rename(&tmp, path);
    }
}

/// What is kept of the smartctl output; None when it has no SMART values.
fn reading(js: &Value) -> Option<Value> {
    let mut v = json!({});
    if let Some(ok) = js.pointer("/smart_status/passed").and_then(Value::as_bool) {
        v["ok"] = json!(ok);
    }
    let table = js.pointer("/ata_smart_attributes/table").and_then(Value::as_array);
    if let Some(table) = table.filter(|t| !t.is_empty()) {
        let ata: Map<String, Value> = table.iter()
            .filter_map(|a| Some((a["id"].as_u64()?.to_string(), json!([a["value"], a.pointer("/raw/value")?]))))
            .collect();
        v["ata"] = Value::Object(ata);
        // the wear of an SSD, when it reports it in the standard way
        let wear = js.pointer("/ata_device_statistics/pages").and_then(Value::as_array).into_iter().flatten()
            .filter_map(|p| p["table"].as_array()).flatten()
            .find(|r| r["name"] == "Percentage Used Endurance Indicator" && r.pointer("/flags/valid") != Some(&json!(false)))
            .and_then(|r| r["value"].as_u64());
        if let Some(n) = wear {
            v["used"] = json!(n);
        }
        return Some(v);
    }
    if let Some(log) = js["nvme_smart_health_information_log"].as_object() {
        let nvme: Map<String, Value> = NVME_FIELDS.iter().filter_map(|k| Some((k.to_string(), log.get(*k).filter(|x| x.is_number())?.clone()))).collect();
        if nvme.is_empty() {
            return None;
        }
        v["nvme"] = Value::Object(nvme);
        return Some(v);
    }
    let mut scsi = Map::new();
    if let Some(n) = js["scsi_grown_defect_list"].as_u64() {
        scsi.insert("grown".into(), json!(n));
    }
    if let Some(n) = js["scsi_percentage_used_endurance_indicator"].as_u64() {
        scsi.insert("used".into(), json!(n));
    }
    let bad: Vec<u64> = ["read", "write", "verify"].iter()
        .filter_map(|k| js["scsi_error_counter_log"][k]["total_uncorrected_errors"].as_u64()).collect();
    if !bad.is_empty() {
        scsi.insert("uncorrected".into(), json!(bad.iter().sum::<u64>()));
    }
    if scsi.is_empty() {
        return None;
    }
    v["scsi"] = Value::Object(scsi);
    Some(v)
}

/// The part of a line whose change is noted at once.
fn errors(v: &Value) -> Value {
    let ata: Vec<&Value> = ATA_ERRORS.iter().map(|id| &v["ata"][id.to_string()][1]).collect();
    let nvme: Vec<&Value> = NVME_ERRORS.iter().map(|k| &v["nvme"][k]).collect();
    json!([v["ok"], ata, nvme, v["scsi"]["grown"], v["scsi"]["uncorrected"]])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("dg-smartlog-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    fn lines(l: &SmartLog, key: &str) -> Vec<Value> {
        fs::read_to_string(l.file(key)).unwrap().lines().map(|x| serde_json::from_str(x).unwrap()).collect()
    }

    fn ata(pending: u64) -> Value {
        json!({"smart_status": {"passed": true}, "ata_smart_attributes": {"table": [
            {"id": 9, "value": 90, "raw": {"value": 1000}}, {"id": 197, "value": 100, "raw": {"value": pending}}]}})
    }

    #[test]
    fn a_line_a_day_and_one_per_new_error() {
        let d = dir("ata");
        let mut l = SmartLog::new(d.clone(), d.clone());
        let (u, t) = ((Some(1000), None), (Some(30), Some(41)));
        assert!(l.note("S1", &ata(0), 100, "2026-01-01", u, t));
        assert!(!l.note("S1", &ata(0), 200, "2026-01-01", u, t));
        assert!(l.note("S1", &ata(8), 300, "2026-01-01", u, t));
        // the service starts again: it goes on where it was
        let mut l = SmartLog::new(d.clone(), d.clone());
        assert!(!l.note("S1", &ata(8), 400, "2026-01-01", u, t));
        assert!(l.note("S1", &ata(8), 500, "2026-01-02", u, t));
        assert_eq!(l.since("S1"), Some(100));
        let v = lines(&l, "S1");
        assert_eq!(v.len(), 3);
        assert_eq!(v[1], json!({"t": 300, "d": "2026-01-01", "ok": true, "poh": 1000, "temp": [30, 41], "ata": {"9": [90, 1000], "197": [100, 8]}}));
        // a counter that never rests does not fill the drive
        for i in 0..100 {
            l.note("S1", &ata(9 + i), 600 + i, "2026-01-02", u, t);
        }
        assert_eq!(lines(&l, "S1").len(), 2 + MAX_PER_DAY as usize);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn the_app_reads_a_copy_where_the_folder_is_closed() {
        let (d, p) = (dir("closed"), dir("public"));
        let mut l = SmartLog::new(d.clone(), p.clone());
        assert!(l.note("a/b", &ata(0), 100, "2026-01-01", (None, None), (None, None)));
        assert_eq!(read(&p, "a/b").unwrap(), read(&d, "a/b").unwrap());
        // the copy is gone after a restart of the computer (/run)
        fs::remove_dir_all(&p).unwrap();
        let mut l = SmartLog::new(d.clone(), p.clone());
        assert!(!l.note("a/b", &ata(0), 200, "2026-01-01", (None, None), (None, None)));
        assert_eq!(read(&p, "a/b").unwrap().lines().count(), 1);
        assert!(read(&p, "other").is_err());
        let _ = (fs::remove_dir_all(&d), fs::remove_dir_all(&p));
    }

    #[test]
    fn a_cut_off_line_does_no_harm() {
        let d = dir("cut");
        let mut l = SmartLog::new(d.clone(), d.clone());
        l.note("S", &ata(0), 100, "2026-01-01", (None, None), (None, None));
        fs::OpenOptions::new().append(true).open(l.file("S")).unwrap().write_all(b"{\"t\": 15").unwrap();
        let mut l = SmartLog::new(d.clone(), d.clone());
        assert!(l.note("S", &ata(0), 200, "2026-01-02", (None, None), (None, None)));
        let text = fs::read_to_string(l.file("S")).unwrap();
        assert_eq!(text.lines().filter(|x| serde_json::from_str::<Value>(x).is_ok()).count(), 2);
        assert_eq!(l.since("S"), Some(100));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn real_samples_and_file_names() {
        let sample = |s: &str| serde_json::from_str::<Value>(s).unwrap();
        let raw = |v: &Value| if v["raw"].is_object() { v["raw"].clone() } else { v.clone() };
        let nvme = reading(&raw(&sample(include_str!("../../tests/fixtures/nvme.json")))).unwrap();
        assert!(nvme["nvme"]["percentage_used"].is_number(), "{nvme}");
        let hdd = reading(&raw(&sample(include_str!("../../tests/fixtures/hdd_bad.json")))).unwrap();
        assert!(hdd["ata"]["5"][1].is_number(), "{hdd}");
        let mut ssd = json!({"ata_smart_attributes": {"table": [{"id": 9, "value": 90, "raw": {"value": 1}}]}});
        assert!(reading(&ssd).unwrap()["used"].is_null());
        ssd["ata_device_statistics"] = json!({"pages": [{"table": null}, {"table": [{"name": "Percentage Used Endurance Indicator", "value": 7, "flags": {"valid": true}}]}]});
        assert_eq!(reading(&ssd).unwrap()["used"], 7);
        let sas = reading(&raw(&sample(include_str!("../../tests/fixtures/sas.json")))).unwrap();
        assert!(sas["scsi"].is_object(), "{sas}");
        assert!(reading(&raw(&sample(include_str!("../../tests/fixtures/usb_flash.json")))).is_none());
        let l = SmartLog::new(PathBuf::from("x"), PathBuf::from("x"));
        assert_eq!(l.file("S5GX-1"), PathBuf::from("x").join("S5GX-1.jsonl"));
        assert_ne!(l.file("a/b"), l.file("a:b"));
        assert!(!l.file("../../etc").to_string_lossy().contains(".."));
    }
}
