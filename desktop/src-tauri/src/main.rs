// Disk Guardian — cross-platform desktop app (Windows, macOS, Linux).
//
//   disk-guardian                      the app (tray icon, window, floating widget)
//   disk-guardian --minimized          start in the tray (autostart)
//   disk-guardian --service            collector service (Windows service / launchd / systemd, as admin / root)
//   disk-guardian --install-service    register + start the collector service (admin / root)
//   disk-guardian --uninstall-service  remove it
//   disk-guardian --once               read every disk once and print the raw JSON (admin / root)
//   disk-guardian --bench <json>       benchmark a folder's drive, one JSON state per line (bench.rs)
//   disk-guardian --disks              Windows: disks as the storage driver lists them, and the NVMe
//                                      health and the read / write counters each one gives through it
//                                      (no smartctl; admin for NVMe)
//   disk-guardian --clear-explorer     Windows: remove the health labels / icons from File Explorer
//   disk-guardian --check-update       print what updates.json offers this installation
//   disk-guardian --download-update    download + verify that update (no install)

// No console window in release builds on Windows (also used by the service).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// the default settings (app.rs) are one big json!
#![recursion_limit = "256"]

mod alerts;
mod app;
mod bench;
mod collector;
mod erase;
#[cfg(windows)]
mod explorer;
mod files;
mod flashtest;
#[cfg(target_os = "linux")]
mod linux;
mod paths;
mod perf;
mod raid;
mod service;
mod smartlog;
mod surface;
#[cfg(windows)]
mod taskbar;
mod tray_icon;
mod unlock;
mod updater;
#[cfg(windows)]
mod windisk;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);

    if has("--service") {
        service::run();
    } else if has("--install-service") {
        let r = service::install();
        if let Err(e) = &r {
            collector::log(&format!("install failed: {e}"));
        }
        std::process::exit(if r.is_ok() { 0 } else { 1 });
    } else if has("--uninstall-service") {
        std::process::exit(if service::uninstall().is_ok() { 0 } else { 1 });
    } else if let Some(i) = args.iter().position(|a| a == "--authorize") {
        // from the app, through the administrator prompt: a test that writes to a drive
        #[cfg(debug_assertions)] // development: the private data folder, see start_write_test
        if let Some(dir) = args.get(i + 2) {
            let bytes = (0..dir.len() / 2).filter_map(|k| u8::from_str_radix(dir.get(k * 2..k * 2 + 2)?, 16).ok()).collect();
            std::env::set_var("DISKGUARDIAN_DATA_DIR", String::from_utf8(bytes).unwrap_or_default());
        }
        let r = collector::authorize(args.get(i + 1).map(String::as_str).unwrap_or(""));
        std::process::exit(if r.is_ok() { 0 } else { 1 });
    } else if let Some(i) = args.iter().position(|a| a == "--bench") {
        std::process::exit(if bench::cli(args.get(i + 1).map(String::as_str).unwrap_or("")) { 0 } else { 2 });
    } else if let Some(i) = args.iter().position(|a| a == "--lock-check") {
        println!("{}", unlock::report(args.get(i + 1).map(String::as_str).unwrap_or("")));
    } else if has("--clear-explorer") {
        #[cfg(windows)]
        explorer::clear_all();
    } else if has("--check-update") {
        updater::print_check();
    } else if has("--download-update") {
        updater::print_download();
    } else if has("--disks") {
        #[cfg(windows)]
        for d in windisk::list() {
            let n = d["number"].as_i64().unwrap_or(-1);
            let nvme = windisk::nvme_read(n, &format!("PhysicalDrive{n}")).map(|r| r.0);
            let io = perf::counters(&[n.to_string()]);
            let out = serde_json::json!({"disk": d, "nvme_via_driver": nvme, "io_counters": io});
            println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
        }
    } else if has("--once") {
        collector::once();
    } else {
        app::run(has("--minimized"));
    }
}
