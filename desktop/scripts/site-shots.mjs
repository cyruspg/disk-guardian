// Pictures of the website, taken from the live demo (docs/demo) in each language and both themes:
//   docs/manual/img/<language>/<name>-<theme>.webp      the manual
//   docs/assets/img/[<language>/]<name>-<theme>.webp    the home page (names that start with "home-"; English has no folder)
//
//   node desktop/scripts/build-demo.mjs && node desktop/scripts/site-shots.mjs [name ...] [--lang=en,fa,ru,zh]
//
// Needs Chrome or Edge (set CHROME to its path if it is not found) and Node 22. The drives are the demo's
// samples; states the demo does not have (a fake flash drive, a lock, an array) are added below.
// Run desktop/scripts/build-site.mjs afterwards: it writes the sizes of the pictures into the pages.
import {spawn} from 'node:child_process';
import {createServer} from 'node:http';
import {existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import path from 'node:path';
import {fileURLToPath} from 'node:url';

const DOCS = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../docs');
const NVME = '#disk=DEMO-NVME-0001', HDD = '#disk=DEMO-HDD-0002', SSD = '#disk=DEMO-SSD-0003', USB = '#disk=DEMO-USB-0005';

// ------------------------------------------------------------------ states (run in the page: S = the state, D(key) = a disk)

const usbTests = `
  const T = S.generated, map = Array.from({length: 100}, (_, i) => (i < 22 ? 96 + i % 5 : 31 + i % 4));
  const u = D('DEMO-USB-0005');
  u.windows.hw.hwid = 'USB\\\\VID_0781&PID_5581';
  u.flash_tests = {
    quick: {type: 'quick', running: false, finished: T - 5400, verdict: 'ok', probe: 'done', points: 64},
    capacity: {type: 'capacity', running: false, finished: T - 3600, verdict: 'ok', written: 43.9e9, ok_bytes: 43.9e9, bad: 0, write_mbps: 38.4, min_write_mbps: 29.7, read_mbps: 131.2,
      cache_bytes: 9.6e9, steady_mbps: 32.1, seconds: 1480, wmap: map, wmedian_mbps: 33},
    speed: {type: 'speed', running: false, finished: T - 1800, seq_write: 97.3, seq_read: 134.8, iops_read: 1870, iops_write: 612},
  };
  u.test_log = [{type: 'quick', at: T - 5400, verdict: 'ok', probe: 'done', points: 64}, {type: 'capacity', at: T - 3600, verdict: 'ok', written: 43.9e9}, {type: 'speed', at: T - 1800, write: 97.3, read: 134.8}];`;
const fakeUsb = `
  const T = S.generated, u = D('DEMO-USB-0005');
  S.disks = [u];
  u.raw.scsi_vendor = 'Generic'; u.raw.scsi_product = 'Flash Disk 1TB'; u.windows.model = 'Generic Flash Disk 1TB';
  u.raw.user_capacity = {blocks: 1953525168, bytes: 1000204886016}; u.windows.size = 1000204886016;
  u.windows.volumes = [{...u.windows.volumes[0], size: 1000200000000, end: 1000200000000, free: 1000100000000}];
  u.windows.hw.hwid = 'USB\\\\VID_ABCD&PID_1234';
  u.flash_tests = {quick: {type: 'quick', running: false, finished: T - 300, verdict: 'fake', probe: 'done', points: 64, real_bytes: 31.2e9}};
  u.test_log = [{type: 'quick', at: T - 300, verdict: 'fake', probe: 'done', points: 64, real: 31.2e9}];`;
const spareNvme = `
  const n = D('DEMO-NVME-0001');
  n.erase.blocked = null; n.repair.blocked = null; n.repair.wipe_blocked = null;
  n.windows.volumes = [{...n.windows.volumes[1], letter: 'K:', label: 'Old SSD'}];`;
const repaired = `
  const T = S.generated, h = D('DEMO-HDD-0002');
  Object.assign(h.read_test, {running: false, progress: 100, finished: T - 7200, errors: 3, avg_mbps: 158.4, min_mbps: 18.2, seconds: 13100, slow: 9});
  h.read_test.map = h.read_test.map.map((v, i) => v ?? 150 - i / 2); h.read_test.blocks = h.read_test.blocks.map((v, i) => (v === -1 ? -2 : v ?? 150 - i / 14));
  h.flash_tests.quickfix = {type: 'quickfix', running: false, started: T - 400, finished: T - 300, seconds: 94, verdict: 'fixed', recovered: 5, zeroed: 2, readable: 0, lost_bytes: 8192,
    files: {count: 3, unknown: 0, list: [{path: 'E:\\\\Photos\\\\2019\\\\IMG_2041.jpg', damaged: false}, {path: 'E:\\\\Backup\\\\old-laptop.zip', damaged: true}, {path: 'E:\\\\Music\\\\Live\\\\07.flac', damaged: false}]}};`;
const testing = `
  const s = D('DEMO-SSD-0003');
  s.raw.ata_smart_data.self_test.status = {value: 244, string: 'in progress, 40% remaining', remaining_percent: 40};
  s.last_request = {action: 'selftest', type: 'long', ok: true, at: S.generated - 1500};`;
const sustained = `
  const n = D('DEMO-NVME-0001');
  n.flash_tests.sustain = {type: 'sustain', running: false, finished: S.generated - 5000, written: 200e9, fast: 6612, steady: 1430, avg: 3120, cache_bytes: 112e9, seconds: 66,
    map: Array.from({length: 100}, (_, i) => (i < 56 ? 6500 + (i * 37) % 180 : 1390 + (i * 23) % 90))};`;
const locked = `
  const u = D('DEMO-USB-0005');
  u.lock.locks = ['bitlocker', 'readonly']; u.windows.writable = false;`;
const array = `
  const a = D('DEMO-HDD-0004'), b = D('DEMO-SSD-0003'), h = D('DEMO-HDD-0002'), copy = x => JSON.parse(JSON.stringify(x));
  const m = [1, 2, 3].map(i => { const c = copy(i === 2 ? h : a); c.key = 'BAY' + i; c.read_test = null; c.windows = null; c.raw.serial_number = 'DEMO-BAY-' + i; c.name = c.path = 'hpssa:0:' + i;
    c.raw.model_name = 'ST8000VN004-3CP101'; c.raw.user_capacity = copy(a.raw.user_capacity); c.temperature.current = 35 + i; c.raid_member = {label: 'Bay ' + i, source: 'smartctl'}; return c; });
  const v = copy(b);
  Object.assign(v, {key: 'DEMO-ARRAY', raw: null, raid: {controller: 'Smart Array P440ar', level: 'RAID 5', status: 'OK', array: 'A', members: ['BAY1', 'BAY2', 'BAY3']}});
  v.windows.model = 'HPE LOGICAL VOLUME'; v.windows.size = 16003126444032; v.windows.volumes = [{...v.windows.volumes[0], letter: 'R:', label: 'Storage', size: 16e12, free: 6.1e12}];
  S.disks = [v, ...m, D('DEMO-NVME-0001')];`;

// ------------------------------------------------------------------ pictures

const click = sel => `document.querySelector(${JSON.stringify(sel)}).click()`;
const card = sel => `document.querySelector(${JSON.stringify(sel)}).closest('.card')`;
const one = sel => `document.querySelector(${JSON.stringify(sel)})`;
const settings = page => [click('#btn-settings'), click(`[data-page="${page}"]`)];
const HOME = {dpr: 1.75, plain: true};
const DLG = {dialog: true, w: 980, h: 820};
/** plain: the demo as it is. name: {hash, w, h, steps, sel (what is cut out), dialog, patch, page, query, wait, fast, dark (looks the same in both themes: one picture)} */
const SHOTS = {
    'dashboard': {w: 1240, h: 556},
    'drive': {hash: NVME, w: 1240, h: 952},
    'drive-menu': {hash: SSD, w: 1000, h: 330, steps: [click('[data-more]')]},
    'health': {hash: HDD, w: 1100, h: 1000, sel: one('.card.health')},
    'life': {hash: SSD, w: 1100, h: 1000, sel: one('.card.life')},
    'temperature': {hash: SSD, w: 900, h: 2600, sel: one('aside.live')},
    'report': {hash: NVME, w: 980, h: 900, steps: [click('[data-report]')], sel: one('#report-dlg'), dialog: true},
    'smart': {hash: `${HDD}&view=smart`, w: 1000, h: 1900, sel: `[...document.querySelectorAll('#view .table')].at(-1).closest('.card')`},
    'history': {hash: `${HDD}&view=smart`, w: 1000, h: 1900, steps: [click('[data-hist-range="365"]')], sel: card('[data-hist]')},
    'performance': {hash: `${NVME}&view=perf`, w: 980, h: 1000, wait: 5000, fast: true},
    'information': {hash: `${NVME}&view=info`, w: 980, h: 820},
    'self-test': {hash: `${SSD}&view=tests`, w: 980, h: 760, patch: testing},
    'surface': {hash: `${HDD}&view=surface`, w: 980, h: 700},
    'surface-test': {hash: `${SSD}&view=surface`, steps: [click('[data-surface=""]')], sel: one('#surface-dlg'), ...DLG},
    'surface-config': {hash: `${SSD}&view=surface`, steps: [click('[data-surface=""]'), click('[data-sf-page="config"]')], sel: one('#surface-dlg'), ...DLG},
    'surface-view': {hash: `${HDD}&view=surface`, steps: [click('[data-surface=""]'), click('[data-sf-page="view"]'), "(document.querySelector('.bv-legend').scrollIntoView({block: 'end'}), 1)"], sel: one('#surface-dlg'), ...DLG, h: 1100},
    'quick-fix': {hash: `${HDD}&view=surface`, w: 980, h: 1200, patch: repaired, sel: card('.sf-files')},
    'benchmark': {hash: `${NVME}&view=bench`, w: 980, h: 860},
    'sustained': {hash: `${NVME}&view=bench`, w: 980, h: 2200, patch: sustained, sel: `[...document.querySelectorAll('.bn > .card')].find(c => c.querySelector('.smap'))`},
    'flash': {hash: USB, w: 1240, h: 700, patch: usbTests},
    'flash-tests': {hash: `${USB}&view=tests`, w: 1100, h: 1160, patch: usbTests},
    'flash-fake': {hash: `${USB}&view=tests`, w: 1100, h: 700, patch: fakeUsb},
    'erase': {hash: `${NVME}&view=erase`, w: 980, h: 620, patch: spareNvme},
    'erase-confirm': {hash: `${NVME}&view=erase`, w: 980, h: 620, patch: spareNvme, steps: [click('[data-erase]')], sel: one('#confirm-dlg'), dialog: true},
    'unlock': {hash: `${USB}&view=unlock`, w: 980, h: 620, patch: locked},
    'raid': {hash: '#disk=DEMO-ARRAY', w: 1240, h: 800, patch: array},
    'settings-general': {steps: settings('general'), sel: one('#settings-dlg'), ...DLG},
    'settings-widget': {steps: settings('widget'), sel: one('#settings-dlg'), ...DLG},
    'settings-alerts': {steps: settings('alerts'), sel: one('#settings-dlg'), ...DLG},
    'settings-email': {steps: settings('email'), sel: one('#settings-dlg'), ...DLG, h: 1200},
    'settings-temps': {steps: settings('temps'), sel: one('#settings-dlg'), ...DLG},
    'settings-disks': {steps: settings('disks'), sel: one('#settings-dlg'), ...DLG},
    'widget': {page: 'widget.html', w: 380, h: 900, sel: one('#panel'), dpr: 2, dark: true, fast: true, wait: 5000},
    'home-dash': {w: 1240, h: 556, ...HOME},
    'home-smart': {hash: `${HDD}&view=smart`, w: 1000, h: 1500, steps: [click('[data-hist-range="365"]')], sel: card('[data-hist]'), ...HOME},
    'home-surface': {hash: `${HDD}&view=surface`, w: 980, h: 1080, steps: [click('[data-surface=""]'), click('[data-sf-page="view"]')], sel: one('#surface-dlg'), dialog: true, ...HOME},
    'home-bench': {hash: `${NVME}&view=bench`, w: 980, h: 820, ...HOME},
    'home-perf': {hash: `${NVME}&view=perf`, w: 980, h: 1000, wait: 5000, fast: true, sel: `document.querySelector('.perf-rate')`, ...HOME},
    'home-alerts': {steps: settings('alerts'), sel: one('#settings-dlg'), dialog: true, w: 980, h: 820, ...HOME},
    'home-report': {hash: NVME, w: 980, h: 900, steps: [click('[data-report]')], sel: one('#report-dlg'), dialog: true, ...HOME},
    'home-widget': {page: 'widget.html', query: '&widget', w: 360, h: 420, sel: one('#panel'), dark: true, ...HOME, dpr: 2},
    'widget-many': {page: 'widget.html', query: '&widget', w: 380, h: 500, sel: one('#panel'), dpr: 2, dark: true},
};

/** The defaults of the app (src-tauri/src/app.rs) where the demo differs, and a filled-in e-mail page. */
const REAL = {autostart: false, 'update-check': true, 'float-opacity': 94, 'float-enabled': false, 'email-server': 'smtp.example.com', 'email-user': 'me@example.com', 'email-to': 'me@example.com', 'email-enabled': true};
const inject = patch => `(() => {
    let api;
    const real = ${JSON.stringify(REAL)};
    Object.defineProperty(window, '__TAURI__', {get: () => api, set(v) {
        const invoke = v.core.invoke;
        v.core.invoke = async (cmd, args) => {
            const r = await invoke(cmd, args);
            if (cmd === 'get_settings')
                return {...r, ...real};
            if (cmd === 'email_password_set')
                return true;
            if (cmd !== 'get_state')
                return r;
            const S = JSON.parse(r.text), D = k => S.disks.find(d => d.key === k);
            ${patch ?? ''}
            return {...r, text: JSON.stringify(S)};
        };
        api = v;
    }});
})();`;
const FAST = 'const _si = window.setInterval; window.setInterval = (f, t, ...a) => _si(f, t === 1000 ? 45 : t, ...a);';
/** A dialog alone, on a transparent page. */
const ALONE = `document.querySelectorAll('.topbar, #view, #banner, #notices').forEach(e => { e.style.visibility = 'hidden'; });
    document.documentElement.style.background = document.body.style.background = 'transparent';
    document.head.append(Object.assign(document.createElement('style'), {textContent: 'dialog::backdrop { background: transparent !important; backdrop-filter: none !important; } dialog { box-shadow: none !important; }'}))`;

// ------------------------------------------------------------------ browser

const TYPES = {html: 'text/html', js: 'text/javascript', css: 'text/css', svg: 'image/svg+xml', woff2: 'font/woff2', ico: 'image/x-icon', json: 'application/json', webp: 'image/webp', png: 'image/png'};
const server = createServer((req, res) => {
    const p = path.join(DOCS, decodeURIComponent(new URL(req.url, 'http://x').pathname));
    const file = p.endsWith(path.sep) ? path.join(p, 'index.html') : p;
    if (!file.startsWith(DOCS) || !existsSync(file))
        return res.writeHead(404).end();
    res.writeHead(200, {'content-type': TYPES[path.extname(file).slice(1)] ?? 'application/octet-stream'}).end(readFileSync(file));
});
await new Promise(r => server.listen(0, '127.0.0.1', r));
const BASE = `http://127.0.0.1:${server.address().port}/demo/ui/app/`;

const chrome = [process.env.CHROME, 'C:/Program Files/Google/Chrome/Application/chrome.exe', 'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe',
    '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', '/usr/bin/google-chrome', '/usr/bin/chromium'].find(p => p && existsSync(p));
if (!chrome)
    throw new Error('Chrome was not found: set CHROME to its path');
const profile = mkdtempSync(path.join(tmpdir(), 'dg-manual-'));
const browser = spawn(chrome, ['--headless=new', '--remote-debugging-port=0', `--user-data-dir=${profile}`, '--no-first-run', '--disable-background-timer-throttling', '--disable-renderer-backgrounding', '--disable-backgrounding-occluded-windows', '--hide-scrollbars', '--force-color-profile=srgb', 'about:blank'], {stdio: ['ignore', 'ignore', 'pipe']});
const port = await new Promise(r => {
    let text = '';
    browser.stderr.on('data', d => {
        text += d;
        const m = text.match(/ws:\/\/[^:]+:(\d+)/);
        if (m)
            r(m[1]);
    });
});
const sleep = ms => new Promise(r => setTimeout(r, ms));

async function shoot(name, lang, theme) {
    const s = SHOTS[name];
    const tab = await (await fetch(`http://127.0.0.1:${port}/json/new?about:blank`, {method: 'PUT'})).json();
    const ws = new WebSocket(tab.webSocketDebuggerUrl);
    await new Promise(r => { ws.onopen = r; });
    let id = 0;
    const waiting = new Map(), errors = [];
    ws.onmessage = e => {
        const m = JSON.parse(e.data);
        waiting.get(m.id)?.(m.result ?? {});
        if (m.method === 'Runtime.exceptionThrown')
            errors.push(m.params.exceptionDetails.exception?.description ?? m.params.exceptionDetails.text);
    };
    const call = (method, params = {}) => new Promise(r => { waiting.set(++id, r); ws.send(JSON.stringify({id, method, params})); });
    const run = async expression => {
        const r = await call('Runtime.evaluate', {expression, returnByValue: true, awaitPromise: true});
        if (r.exceptionDetails)
            errors.push(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
        return r.result?.value;
    };
    await call('Page.enable');
    await call('Runtime.enable');
    await call('Emulation.setFocusEmulationEnabled', {enabled: true}); // several tabs at once: none may count as hidden
    await call('Emulation.setDeviceMetricsOverride', {width: s.w, height: s.h, deviceScaleFactor: s.dpr ?? 1.5, mobile: false});
    await call('Emulation.setEmulatedMedia', {features: [{name: 'prefers-color-scheme', value: theme}, {name: 'prefers-reduced-motion', value: 'reduce'}]});
    await call('Page.addScriptToEvaluateOnNewDocument', {source: `${s.plain ? '' : inject(s.patch)}${s.fast ? FAST : ''}`});
    await call('Page.navigate', {url: `${BASE}${s.page ?? ''}?lang=${lang}&theme=${theme}${s.query ?? ''}${s.fast ? '&fast' : ''}${s.hash ?? ''}`});
    const ready = s.page ? "document.querySelector('#panel')?.childElementCount" : "document.querySelector('#view .card, #view .health, #view .ftests, #view .hcells')";
    for (let i = 0; i < 60 && !await run(`Boolean(${ready})`); i++)
        await sleep(200);
    await sleep(s.wait ?? 1100);
    const until = async expression => {
        for (let i = 0; i < 50; i++) {
            if (await run(`(() => { try { return Boolean(${expression}); } catch { return false; } })()`))
                return;
            await sleep(150);
        }
        errors.push(`not found: ${expression}`);
    };
    for (const step of s.steps ?? []) {
        await until(step.replace(/\.click\(\)$/, ''));
        await run(`${step};0`);
        await sleep(450);
    }
    if (s.sel)
        await until(s.sel);
    if (s.dialog || s.page)
        await run(`${s.page ? "document.documentElement.style.background = document.body.style.background = 'transparent'" : ALONE};0`);
    await run('document.activeElement?.blur(); document.getAnimations().forEach(a => { try { a.finish(); } catch {} }); 0'); // no focus ring, no half-open dialog
    await sleep(300);
    const shot = {format: 'webp', quality: 82};
    if (s.sel) {
        const r = await run(`(() => { const r = (${s.sel}).getBoundingClientRect(); return [r.x + scrollX, r.y + scrollY, r.width, r.height]; })()`);
        if (r)
            shot.clip = {x: r[0], y: r[1], width: r[2], height: r[3], scale: 1};
        await call('Emulation.setDefaultBackgroundColorOverride', {color: {r: 0, g: 0, b: 0, a: 0}});
    }
    const {data} = await call('Page.captureScreenshot', shot);
    if (!data)
        return console.log(`${name} ${lang} ${theme}: no picture. ${errors[0] ?? ''}`);
    const dir = path.join(DOCS, name.startsWith('home-') ? `assets/img/${lang === 'en' ? '' : lang}` : `manual/img/${lang}`);
    mkdirSync(dir, {recursive: true});
    writeFileSync(path.join(dir, `${name.replace('home-', '')}-${theme}.webp`), Buffer.from(data, 'base64'));
    if (errors.length)
        console.log(`${name} ${lang} ${theme}: ${errors[0]}`);
    await call('Page.close').catch(() => {});
}

const args = process.argv.slice(2), langs = args.find(a => a.startsWith('--lang='))?.slice(7).split(',') ?? ['en', 'fa', 'ru', 'zh'];
const chosen = args.filter(a => !a.startsWith('--')), names = chosen.length ? chosen : Object.keys(SHOTS);
const jobs = names.flatMap(n => langs.flatMap(l => (SHOTS[n].dark ? ['dark'] : ['dark', 'light']).map(t => [n, l, t])));
await Promise.all(Array.from({length: 6}, async () => {
    for (let j; (j = jobs.shift());) {
        let timer;
        const late = new Promise((_, no) => { timer = setTimeout(() => no(new Error('no answer')), 40000); });
        await Promise.race([shoot(...j), late]).catch(e => console.log(`${j.join(' ')}: ${e.message}`));
        clearTimeout(timer);
    }
}));
browser.kill();
server.close();
await sleep(500);
try {
    rmSync(profile, {recursive: true, force: true});
} catch {} // Windows may still hold a file; it is a temporary folder
process.exit(0);
