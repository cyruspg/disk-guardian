//! Self-update from a JSON manifest (`updates.json` in the GitHub repo, same layout
//! as other projects' update manifests):
//!
//! ```json
//! {
//!   "releases":  { "1.6.0": { "release_url": ".../releases/tag/v1.6.0",
//!                             "base_url":    ".../releases/download/v1.6.0/",
//!                             "checksums_file": "SHA256SUMS.txt",
//!                             "signature_file": "SHA256SUMS.txt.sig",
//!                             "notes": { "en": "...", "fa": "..." } } },
//!   "platforms": { "windows": { "version": "1.6.0", "mandatory": false,
//!                               "downloads": { "installer-x64": { "file": "Disk-Guardian-Windows-Setup-x64.exe" }, ... } },
//!                  "macos":   { ... },
//!                  "linux":   { ... } },
//!   "announcements": [ ... shown by the UI (js/updates.js) ... ]
//! }
//! ```
//!
//! Every release carries SHA256SUMS.txt and SHA256SUMS.txt.sig, an Ed25519 signature
//! (hex) of that file made with the release key (`node scripts/release.mjs`). The app
//! only installs a file whose hash is listed in a correctly signed SHA256SUMS.txt.
//! Downloads use the system curl (Windows 10+, macOS, the Linux packages depend on it).
//!
//! Download keys (see `Kind`; scripts/release.mjs writes the same names):
//!   windows  installer-{x64,x86,arm64} (NSIS) · portable-{x64,x86,arm64} (zip, not self-updating)
//!   macos    app-{aarch64,x64} (.app.tar.gz, used here) · dmg-{aarch64,x64}
//!   linux    deb-{amd64,arm64} · rpm-{x86_64,aarch64} · appimage-{x86_64,aarch64}

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;
use tauri::{AppHandle, Emitter};

/// The manifest, tried in order: GitHub, then mirrors for networks where one of them is
/// blocked (jsDelivr under its other names, and the GitHub API, which has its own host).
/// The repository moved from astatinestudio to cyruspg: the old names, which GitHub
/// redirects, are the last resort.
const MANIFEST_URLS: &[&str] = &[
    "https://raw.githubusercontent.com/cyruspg/disk-guardian/main/updates.json",
    "https://cdn.jsdelivr.net/gh/cyruspg/disk-guardian@main/updates.json",
    "https://fastly.jsdelivr.net/gh/cyruspg/disk-guardian@main/updates.json",
    "https://gcore.jsdelivr.net/gh/cyruspg/disk-guardian@main/updates.json",
    "https://api.github.com/repos/cyruspg/disk-guardian/contents/updates.json?ref=main",
    "https://raw.githubusercontent.com/astatinestudio/disk-guardian/main/updates.json",
    "https://cdn.jsdelivr.net/gh/astatinestudio/disk-guardian@main/updates.json",
];

/// Ed25519 public key of the release signing key (hex, 32 bytes), written by
/// `node scripts/release.mjs keygen`.
const PUBLIC_KEY_HEX: &str = "e716d657d2e72a2c6f1afa6e55cc0991cccbe68cf5edc9744297c9f6372d014f";

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

fn platform_key() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

/// How this copy was installed, which decides how it updates itself.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    /// Windows NSIS installer (uninstall.exe next to the exe)
    Installer,
    /// macOS .app bundle
    App,
    Deb,
    Rpm,
    /// Linux AppImage ($APPIMAGE)
    AppImage,
    /// portable zip, development build, unknown package: no self-update
    Manual,
}

fn appimage_path() -> Option<PathBuf> {
    std::env::var_os("APPIMAGE").filter(|p| !p.is_empty()).map(PathBuf::from).filter(|p| p.is_file())
}

fn kind() -> Kind {
    let Ok(exe) = std::env::current_exe() else { return Kind::Manual };
    if cfg!(windows) {
        if exe.parent().is_some_and(|d| d.join("uninstall.exe").is_file()) { Kind::Installer } else { Kind::Manual }
    } else if cfg!(target_os = "macos") {
        if app_bundle(&exe).is_some() { Kind::App } else { Kind::Manual }
    } else if appimage_path().is_some() {
        Kind::AppImage
    } else if exe == Path::new("/usr/bin/disk-guardian") {
        let owns = |cmd: &str, args: &[&str]| Command::new(cmd).args(args).output().is_ok_and(|o| o.status.success());
        if owns("dpkg-query", &["-W", "disk-guardian"]) {
            Kind::Deb
        } else if owns("rpm", &["-q", "disk-guardian"]) {
            Kind::Rpm
        } else {
            Kind::Manual
        }
    } else {
        Kind::Manual
    }
}

/// The manifest download this copy installs itself from.
fn download_key(kind: Kind) -> Option<String> {
    let (x64, arm) = (cfg!(target_arch = "x86_64"), cfg!(target_arch = "aarch64"));
    Some(match kind {
        Kind::Installer => format!("installer-{}", if x64 { "x64" } else if arm { "arm64" } else { "x86" }),
        Kind::App => format!("app-{}", if arm { "aarch64" } else { "x64" }),
        Kind::Deb => format!("deb-{}", if arm { "arm64" } else { "amd64" }),
        Kind::Rpm => format!("rpm-{}", if arm { "aarch64" } else { "x86_64" }),
        Kind::AppImage => format!("appimage-{}", if arm { "aarch64" } else { "x86_64" }),
        Kind::Manual => return None,
    })
}

// ------------------------------------------------------------------ versions

fn parse_version(v: &str) -> Vec<u64> {
    v.trim().trim_start_matches('v').split(['.', '-', '+']).take(3).map(|p| p.parse().unwrap_or(0)).collect()
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    let (mut a, mut b) = (parse_version(candidate), parse_version(current));
    a.resize(3, 0);
    b.resize(3, 0);
    a > b
}

// ------------------------------------------------------------------ http (system curl)

/// curl through `proxy` (None: a direct connection, or curl's own *_proxy variables).
fn curl(proxy: Option<&str>) -> Command {
    let mut cmd = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
    crate::collector::hide_window(&mut cmd);
    cmd.args(["-fsSL", "--retry", "2", "--connect-timeout", "15"]);
    if std::env::var_os("DISKGUARDIAN_UPDATE_URL").is_none() {
        cmd.args(["--proto", "=https"]);
    }
    if let Some(p) = proxy {
        cmd.args(["--proxy", p]);
    }
    cmd
}

/// Ways to reach the internet, in order: the system proxy first (the one the browser uses,
/// which curl does not read by itself: a VPN in proxy mode), then a direct connection.
fn routes() -> Vec<Option<String>> {
    let mut v: Vec<Option<String>> = system_proxy().into_iter().map(Some).collect();
    v.push(None);
    v
}

/// The proxy that worked last, tried first by the next request.
static GOOD_ROUTE: std::sync::Mutex<Option<Option<String>>> = std::sync::Mutex::new(None);

fn ordered_routes() -> Vec<Option<String>> {
    let mut v = routes();
    if let Some(good) = GOOD_ROUTE.lock().ok().and_then(|g| g.clone()) {
        if let Some(i) = v.iter().position(|r| *r == good) {
            let r = v.remove(i);
            v.insert(0, r);
        }
    }
    v
}

fn remember_route(r: &Option<String>) {
    if let Ok(mut g) = GOOD_ROUTE.lock() {
        *g = Some(r.clone());
    }
}

fn fetch_with(url: &str, max_secs: u32, extra: &[&str]) -> Result<Vec<u8>, String> {
    let mut last = String::new();
    for route in ordered_routes() {
        let out = curl(route.as_deref()).args(["--max-time", &max_secs.to_string()]).args(extra).arg(url).output()
            .map_err(|e| format!("curl: {e}"))?;
        if out.status.success() {
            remember_route(&route);
            return Ok(out.stdout);
        }
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        last = if err.is_empty() { format!("download failed: {url}") } else { err };
    }
    Err(last)
}

fn fetch(url: &str, max_secs: u32) -> Result<Vec<u8>, String> {
    // the GitHub API sends the file itself only when asked for the raw form
    let raw: &[&str] = if url.contains("api.github.com/") { &["-H", "Accept: application/vnd.github.raw"] } else { &[] };
    fetch_with(url, max_secs, raw)
}

/// Size announced by the server (last Content-Length of the redirect chain).
fn remote_size(url: &str, route: Option<&str>) -> Option<u64> {
    let out = curl(route).args(["-I", "--max-time", "30", url]).output().ok()?;
    String::from_utf8_lossy(&out.stdout).lines().rev()
        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse().ok()))
}

fn download(url: &str, dest: &Path, mut progress: impl FnMut(u64, Option<u64>)) -> Result<(), String> {
    let mut last = format!("download failed: {url}");
    for route in ordered_routes() {
        let total = remote_size(url, route.as_deref());
        let _ = std::fs::remove_file(dest);
        let mut child = curl(route.as_deref()).args(["--max-time", "1800", "-o"]).arg(dest).arg(url)
            .stderr(std::process::Stdio::piped()).spawn()
            .map_err(|e| format!("curl: {e}"))?;
        let ok = loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                break status.success();
            }
            progress(std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0), total);
            std::thread::sleep(std::time::Duration::from_millis(300));
        };
        if ok {
            remember_route(&route);
            let n = std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
            progress(n, total.or(Some(n)));
            return Ok(());
        }
        let mut err = String::new();
        if let Some(mut e) = child.stderr.take() {
            use std::io::Read;
            let _ = e.read_to_string(&mut err);
        }
        if !err.trim().is_empty() {
            last = err.trim().to_string();
        }
    }
    Err(last)
}

// ------------------------------------------------------------------ system proxy

/// "host:port", "http=h:p;https=h:p;socks=h:p" or a URL -> a proxy URL for curl.
#[cfg_attr(not(windows), allow(dead_code))]
fn proxy_url(spec: &str) -> Option<String> {
    let spec = spec.trim();
    if spec.is_empty() {
        return None;
    }
    if spec.contains('=') {
        let part = |k: &str| spec.split(';').find_map(|p| p.trim().strip_prefix(k)?.strip_prefix('=').map(str::trim).filter(|v| !v.is_empty()));
        if let Some(v) = part("https").or_else(|| part("http")) {
            return proxy_url(v);
        }
        return part("socks").map(|v| format!("socks5h://{}", v.split("://").last().unwrap_or(v)));
    }
    Some(if spec.contains("://") { spec.to_string() } else { format!("http://{spec}") })
}

#[cfg(windows)]
fn system_proxy() -> Option<String> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ};
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let key = wide(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings");
    let mut on: u32 = 0;
    let mut n = 4u32;
    let rc = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), wide("ProxyEnable").as_ptr(), RRF_RT_REG_DWORD,
            std::ptr::null_mut(), &mut on as *mut u32 as *mut _, &mut n)
    };
    if rc != 0 || on == 0 {
        return None;
    }
    let mut buf = vec![0u16; 1024];
    let mut n = (buf.len() * 2) as u32;
    let rc = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), wide("ProxyServer").as_ptr(), RRF_RT_REG_SZ,
            std::ptr::null_mut(), buf.as_mut_ptr() as *mut _, &mut n)
    };
    if rc != 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    proxy_url(&String::from_utf16_lossy(&buf[..len]))
}

#[cfg(target_os = "macos")]
fn system_proxy() -> Option<String> {
    let out = Command::new("scutil").arg("--proxy").output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let val = |k: &str| text.lines().find_map(|l| {
        let (a, b) = l.split_once(':')?;
        (a.trim() == k).then(|| b.trim().to_string())
    });
    for (on, host, port, scheme) in [("HTTPSEnable", "HTTPSProxy", "HTTPSPort", "http"), ("HTTPEnable", "HTTPProxy", "HTTPPort", "http"),
                                     ("SOCKSEnable", "SOCKSProxy", "SOCKSPort", "socks5h")] {
        if val(on).as_deref() == Some("1") {
            if let (Some(h), Some(p)) = (val(host), val(port)) {
                return Some(format!("{scheme}://{h}:{p}"));
            }
        }
    }
    None
}

#[cfg(all(unix, not(target_os = "macos")))]
fn system_proxy() -> Option<String> {
    // GNOME settings (the *_proxy variables are read by curl itself)
    let get = |schema: &str, key: &str| Command::new("gsettings").args(["get", schema, key]).output().ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().trim_matches('\'').to_string());
    if get("org.gnome.system.proxy", "mode").as_deref() != Some("manual") {
        return None;
    }
    for (schema, scheme) in [("org.gnome.system.proxy.https", "http"), ("org.gnome.system.proxy.http", "http"), ("org.gnome.system.proxy.socks", "socks5h")] {
        let host = get(schema, "host").unwrap_or_default();
        let port = get(schema, "port").unwrap_or_default();
        if !host.is_empty() && port != "0" && !port.is_empty() {
            return Some(format!("{scheme}://{host}:{port}"));
        }
    }
    None
}

// ------------------------------------------------------------------ manifest

fn manifest_urls() -> Vec<String> {
    if let Some(u) = std::env::var_os("DISKGUARDIAN_UPDATE_URL") {
        return vec![u.to_string_lossy().into_owned()];
    }
    MANIFEST_URLS.iter().map(|u| u.to_string()).collect()
}

fn load_manifest() -> Result<Value, String> {
    let mut last = String::from("no update source");
    for url in manifest_urls() {
        // raw.githubusercontent.com / jsDelivr cache for a few minutes: bypass with a query
        let sep = if url.contains('?') { '&' } else { '?' };
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() / 60).unwrap_or(0);
        let url = if url.starts_with("http") { format!("{url}{sep}t={stamp}") } else { url };
        match fetch(&url, 30).and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|e| format!("invalid updates.json: {e}"))) {
            Ok(v) if v.is_object() => return Ok(v),
            Ok(_) => last = "invalid updates.json".into(),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// What the manifest offers this platform.
struct Offer {
    version: String,
    mandatory: bool,
    release: Value,
    file: Option<String>,
}

fn offer(manifest: &Value) -> Option<Offer> {
    let mut plat = manifest.pointer(&format!("/platforms/{}", platform_key()))?;
    // channel layout ({"stable": {...}, "latest": {...}}) like the Android entry of other manifests
    if plat.get("version").is_none() {
        plat = plat.get("stable")?;
    }
    let version = plat["version"].as_str()?.to_string();
    let release = manifest["releases"][&version].clone();
    let file = download_key(kind()).and_then(|k| plat["downloads"][k]["file"].as_str().map(str::to_string));
    Some(Offer { version, mandatory: plat["mandatory"] == true, release, file })
}

/// Can this installation replace itself?
fn installable() -> bool {
    let has = |cmd: &str| Command::new("which").arg(cmd).output().is_ok_and(|o| o.status.success());
    match kind() {
        Kind::Installer | Kind::App => true,
        Kind::Deb | Kind::Rpm => has("pkexec"),
        Kind::AppImage => true,
        Kind::Manual => false,
    }
}

fn app_bundle(exe: &Path) -> Option<PathBuf> {
    exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")).map(Path::to_path_buf)
}

fn check() -> Result<Value, String> {
    let manifest = load_manifest()?;
    let o = offer(&manifest);
    let available = o.as_ref().is_some_and(|o| is_newer(&o.version, VERSION));
    Ok(json!({
        "current": VERSION,
        "platform": platform_key(),
        "checked": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        "available": available,
        "version": o.as_ref().map(|o| o.version.clone()),
        "mandatory": available && o.as_ref().is_some_and(|o| o.mandatory),
        "notes": o.as_ref().map(|o| o.release["notes"].clone()).unwrap_or(Value::Null),
        "release_url": o.as_ref().and_then(|o| o.release["release_url"].as_str().map(str::to_string)),
        "install_kind": format!("{:?}", kind()).to_lowercase(),
        "installable": available && installable() && o.as_ref().is_some_and(|o| o.file.is_some()) && !PUBLIC_KEY_HEX.is_empty(),
        "announcements": manifest.get("announcements").cloned().unwrap_or(json!([])),
    }))
}

// ------------------------------------------------------------------ verification

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    let s = s.trim();
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

fn verify_signature(data: &[u8], sig_text: &str) -> Result<(), String> {
    use ed25519_dalek::{Signature, Verifier, VerifyingKey};
    let key: [u8; 32] = hex_decode(PUBLIC_KEY_HEX).and_then(|k| k.try_into().ok()).ok_or("no release key in this build")?;
    let sig: [u8; 64] = hex_decode(sig_text).and_then(|s| s.try_into().ok()).ok_or("malformed signature file")?;
    VerifyingKey::from_bytes(&key).map_err(|e| e.to_string())?
        .verify(data, &Signature::from_bytes(&sig))
        .map_err(|_| "the signature of SHA256SUMS.txt is not valid".to_string())
}

fn sha256_file(path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// `<sha256>  <file>` lines (sha256sum format, `*` binary marker allowed).
fn expected_hash(sums: &str, file: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let mut it = l.split_whitespace();
        let (h, f) = (it.next()?, it.next()?);
        (f.trim_start_matches('*') == file).then(|| h.to_ascii_lowercase())
    })
}

// ------------------------------------------------------------------ install

#[cfg(unix)]
fn shq(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Starts the platform installer in a detached helper that waits for this process to
/// exit, installs (one administrator prompt) and starts the new version.
/// Windows: start `file` with administrator rights (the UAC prompt, owned by window `hwnd`).
/// Returns once the user has answered the prompt; an error when it was declined.
#[cfg(windows)]
fn run_elevated(file: &Path, args: &str, hwnd: isize) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW};
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (verb, path, params) = (wide("runas"), wide(&file.display().to_string()), wide(args));
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOASYNC;
    info.hwnd = hwnd as _;
    info.lpVerb = verb.as_ptr();
    info.lpFile = path.as_ptr();
    info.lpParameters = params.as_ptr();
    info.nShow = SW_SHOWNORMAL;
    if unsafe { ShellExecuteExW(&mut info) } != 0 {
        return Ok(());
    }
    let e = std::io::Error::last_os_error();
    // ERROR_CANCELLED: "No" in the administrator prompt
    Err(if e.raw_os_error() == Some(1223) { "cancelled".into() } else { e.to_string() })
}

fn launch_installer(file: &Path, dir: &Path, hwnd: isize) -> Result<(), String> {
    #[cfg(not(windows))]
    let _ = hwnd;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let pid = std::process::id();
    #[cfg(windows)]
    {
        // The administrator prompt is asked for here, by the app itself while its window is
        // in front: asked for by a hidden helper, Windows often only flashes it in the taskbar
        // and the update silently never happens. The installer (/S silent) stops the service,
        // closes this app if it is still running and, with /R, starts the new version as the
        // signed-in user (not elevated).
        let _ = (pid, dir, &exe);
        run_elevated(file, "/S /R", hwnd)
    }
    #[cfg(target_os = "macos")]
    {
        let app = app_bundle(&exe).ok_or("not running from an .app bundle")?;
        let app = app.display().to_string();
        let new_dir = dir.join("new");
        // runs as root (one password prompt): replace the bundle, restart the collector
        let root = format!(
            "set -e\nrm -rf {new}\nmkdir -p {new}\ntar -xzf {file} -C {new}\nNEW=$(find {new} -maxdepth 1 -name '*.app' | head -n 1)\n\
             [ -n \"$NEW\" ]\nrm -rf {app}\nmv \"$NEW\" {app}\nxattr -dr com.apple.quarantine {app} 2>/dev/null || true\n\
             launchctl kickstart -k system/io.github.diskguardian.collector 2>/dev/null || true\n",
            new = shq(&new_dir.display().to_string()), file = shq(&file.display().to_string()), app = shq(&app));
        let root_sh = dir.join("root.sh");
        std::fs::write(&root_sh, root).map_err(|e| e.to_string())?;
        let osa = format!("do shell script \"/bin/sh {}\" with administrator privileges",
            root_sh.display().to_string().replace('\\', "\\\\").replace('"', "\\\""));
        let script = format!(
            "while kill -0 {pid} 2>/dev/null; do sleep 0.5; done\n/usr/bin/osascript -e {} || true\nopen {}\n",
            shq(&osa), shq(&app));
        let sh = dir.join("install.sh");
        std::fs::write(&sh, script).map_err(|e| e.to_string())?;
        Command::new("/bin/sh").arg(&sh).spawn().map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let f = shq(&file.display().to_string());
        let relaunch = |path: &str| format!("setsid {path} >/dev/null 2>&1 &");
        let mut lines = vec![format!("while kill -0 {pid} 2>/dev/null; do sleep 0.5; done")];
        match kind() {
            Kind::Deb => {
                lines.push(format!("pkexec /usr/bin/apt-get install -y --allow-downgrades {f} || true"));
                lines.push(relaunch(&shq(&exe.display().to_string())));
            }
            // dnf (Fedora / RHEL), zypper (openSUSE), else plain rpm
            Kind::Rpm => {
                lines.push(format!(
                    "pkexec /bin/sh -c 'if command -v dnf >/dev/null; then dnf install -y \"$0\"; \
                     elif command -v zypper >/dev/null; then zypper --non-interactive install --allow-unsigned-rpm \"$0\"; \
                     else rpm -Uvh --replacepkgs \"$0\"; fi' {f} || true"));
                lines.push(relaunch(&shq(&exe.display().to_string())));
            }
            Kind::AppImage => {
                let target = appimage_path().ok_or("no AppImage")?;
                let t = shq(&target.display().to_string());
                // replace the AppImage (password only when its folder is not writable), then
                // restart the collector service when it runs from this AppImage
                lines.push(format!("chmod 755 {f}"));
                lines.push(format!("if [ -w \"$(dirname {t})\" ]; then mv -f {f} {t}; else pkexec /bin/mv -f {f} {t}; fi"));
                lines.push(format!(
                    "if systemctl is-active --quiet disk-guardian.service && grep -qF {t} /etc/systemd/system/disk-guardian.service 2>/dev/null; \
                     then pkexec /bin/systemctl restart disk-guardian.service || true; fi"));
                lines.push(relaunch(&t));
            }
            _ => return Err("this installation cannot update itself".into()),
        }
        let script = lines.join("\n") + "\n";
        let sh = dir.join("install.sh");
        std::fs::write(&sh, script).map_err(|e| e.to_string())?;
        Command::new("setsid").arg("/bin/sh").arg(&sh).spawn()
            .or_else(|_| Command::new("/bin/sh").arg(&sh).spawn())
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// Download + verify the offered update. Returns the verified installer file.
fn prepare(mut progress: impl FnMut(u64, Option<u64>)) -> Result<(PathBuf, PathBuf), String> {
    let manifest = load_manifest()?;
    let o = offer(&manifest).ok_or("no update for this platform")?;
    if !is_newer(&o.version, VERSION) {
        return Err("already up to date".into());
    }
    let file = o.file.ok_or("no download for this platform")?;
    let base = o.release["base_url"].as_str().ok_or("release without base_url")?;
    let base = if base.ends_with('/') { base.to_string() } else { format!("{base}/") };
    let sums_name = o.release["checksums_file"].as_str().unwrap_or("SHA256SUMS.txt");
    let sig_name = o.release["signature_file"].as_str().unwrap_or("SHA256SUMS.txt.sig");
    let safe = |n: &str| !n.is_empty() && !n.contains(['/', '\\']) && n != "..";
    if !safe(&file) || !safe(sums_name) || !safe(sig_name) {
        return Err("invalid file name in updates.json".into());
    }

    let sums = fetch(&format!("{base}{sums_name}"), 60)?;
    let sig = fetch(&format!("{base}{sig_name}"), 60)?;
    verify_signature(&sums, &String::from_utf8_lossy(&sig))?;
    let sums = String::from_utf8_lossy(&sums).into_owned();
    let want = expected_hash(&sums, &file).ok_or("the file is not listed in SHA256SUMS.txt")?;

    let dir = std::env::temp_dir().join("disk-guardian-update").join(&o.version);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = dir.join(&file);
    if !dest.is_file() || sha256_file(&dest)? != want {
        download(&format!("{base}{file}"), &dest, &mut progress)?;
        if sha256_file(&dest)? != want {
            let _ = std::fs::remove_file(&dest);
            return Err("the downloaded file is damaged (SHA-256 mismatch)".into());
        }
    }
    Ok((dest, dir))
}

// ------------------------------------------------------------------ commands

#[tauri::command]
pub async fn check_update() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(check).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn install_update(app: AppHandle) -> Result<(), String> {
    let handle = app.clone();
    let (file, dir) = tauri::async_runtime::spawn_blocking(move || prepare(|done, total| {
        let _ = handle.emit("update-progress", json!({"done": done, "total": total}));
    })).await.map_err(|e| e.to_string())??;
    // the main window owns the administrator prompt, so Windows shows it in front
    #[cfg(windows)]
    let hwnd = tauri::Manager::get_webview_window(&app, "main").and_then(|w| w.hwnd().ok()).map(|h| h.0 as isize).unwrap_or(0);
    #[cfg(not(windows))]
    let hwnd = 0;
    launch_installer(&file, &dir, hwnd)?;
    let _ = app.emit("update-installing", ());
    std::thread::sleep(std::time::Duration::from_millis(600));
    app.exit(0);
    Ok(())
}

/// Opens an https link in the default browser (release notes, announcements).
#[tauri::command]
pub fn open_url(url: String) -> Result<(), String> {
    if !url.starts_with("https://") || url.chars().any(|c| c.is_whitespace() || c == '"') {
        return Err("only https links".into());
    }
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("rundll32.exe");
        c.args(["url.dll,FileProtocolHandler", &url]);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        c.arg(&url);
        c
    } else {
        let mut c = Command::new("xdg-open");
        c.arg(&url);
        c
    };
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// `disk-guardian --check-update`: print what the manifest offers (debugging).
pub fn print_check() {
    match check() {
        Ok(v) => println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default()),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

/// `disk-guardian --download-update`: download + verify the offered update, no install.
pub fn print_download() {
    match prepare(|_, _| {}) {
        Ok((file, _)) => println!("verified: {}", file.display()),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_specs() {
        assert_eq!(proxy_url("127.0.0.1:10809").as_deref(), Some("http://127.0.0.1:10809"));
        assert_eq!(proxy_url("http=127.0.0.1:8080;https=127.0.0.1:8443").as_deref(), Some("http://127.0.0.1:8443"));
        assert_eq!(proxy_url("socks=127.0.0.1:1080").as_deref(), Some("socks5h://127.0.0.1:1080"));
        assert_eq!(proxy_url("socks5://127.0.0.1:1080").as_deref(), Some("socks5://127.0.0.1:1080"));
        assert_eq!(proxy_url(" ").as_deref(), None);
    }

    #[test]
    fn versions() {
        assert!(is_newer("1.6.0", "1.5.0"));
        assert!(is_newer("v1.10.0", "1.9.9"));
        assert!(!is_newer("1.5.0", "1.5.0"));
        assert!(!is_newer("1.4.9", "1.5.0"));
    }

    #[test]
    fn sums() {
        let s = "abc123  Disk-Guardian-Linux-amd64.deb\nDEF  *Disk-Guardian-Windows-Setup-x64.exe\n";
        assert_eq!(expected_hash(s, "Disk-Guardian-Linux-amd64.deb").as_deref(), Some("abc123"));
        assert_eq!(expected_hash(s, "Disk-Guardian-Windows-Setup-x64.exe").as_deref(), Some("def"));
        assert_eq!(expected_hash(s, "other"), None);
    }
}
