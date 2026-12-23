// Benchmark tab: sequential and random speeds as CrystalDiskMark measures them, a real copy,
// the sustained write (fast cache), what the numbers mean, earlier results and a picture of
// the result to share. The collector does the work (bench.rs).
import {_, getLanguage, isRtl, fmt, esc, icon, kv, lvl, invoke, displayName, toast} from './common.js';
import {finished, benchVerdict, benchTrend} from '../lib/normalize.js';
import {speedMap, took} from './flash.js';
import {benchScene, sceneCard, speedShare, dialDash} from './art.js';
import {perfId} from './perf.js';

const ROWS = [
    ['seq_q8', 'SEQ1M Q8T1', () => _('Large files, 8 requests at once')],
    ['seq_q1', 'SEQ1M Q1T1', () => _('Large files, one after another')],
    ['rnd_q32', 'RND4K Q32T1', () => _('Small blocks, 32 requests at once')],
    ['rnd_q1', 'RND4K Q1T1', () => _('Small blocks, one after another')],
];
/** full width of the bars: the fastest drives of today */
const TOP_MBPS = 14000;
const RATING = {
    excellent: [() => _('Excellent'), 'good'], good: [() => _('Good'), 'good'],
    fair: [() => _('Fair'), 'unknown'], slow: [() => _('Slow'), 'warning'],
};
const iso = s => `\u2068${s}\u2069`;
const pct = v => `${fmt.num(v)}${getLanguage() === 'fa' ? '٪' : '%'}`;
const speed = v => (typeof v === 'number' ? fmt.num(v, v < 10 ? 2 : v < 100 ? 1 : 0) : '—');
const mbs = v => (typeof v === 'number' ? _('{v} MB/s', {v: speed(v)}) : null);
const req = o => esc(JSON.stringify(o));
const when = ts => new Date(ts * 1000).toLocaleString(getLanguage(), {dateStyle: 'medium', timeStyle: 'short'});
const busy = d => Boolean(d.read_test?.running || Object.values(d.flash_tests ?? {}).some(t => t?.running));

/** quick = 1 run, standard = the best of 3 */
let runs = 3;

export function setBenchRuns(n) {
    runs = Number(n) === 1 ? 1 : 3;
}

function errorText(e) {
    if (e === 'no_volume')
        return _('This drive has no volume (drive letter / mount point) to write the test files to.');
    if (e === 'not enough free space')
        return _('Not enough free space on the drive.');
    return e;
}

function phaseText(t) {
    if (t.phase === 'copy')
        return _('Copying files…');
    if (t.phase === 'sustain')
        return _('Writing without a pause…');
    const m = String(t.phase ?? '').match(/^(\w+_q\d+)_(read|write)$/);
    const row = m && ROWS.find(r => r[0] === m[1]);
    return row ? `${iso(row[1])} · ${m[2] === 'read' ? _('Read') : _('Write')}` : _('Writing the test file…');
}

function progress(t, d) {
    const p = Math.min(100, Number(t.progress) || 0);
    return `<div class="running"><div class="bn-run"><b>${esc(phaseText(t))}</b><span>${esc(pct(Math.floor(p)))}</span></div>
      <span class="bar"><i class="fill-good" style="inline-size:${p}%"></i></span>${liveChart(d)}</div>`;
}

function stopBtn(d) {
    return `<button class="btn btn-pill" data-req='${req({action: 'flashtest_abort', disk: d.key})}'>${icon('stop')}${esc(_('Stop'))}</button>`;
}

function outcome(t) {
    if (!t || t.running)
        return '';
    if (t.error)
        return `<p class="t-warn">${esc(errorText(t.error))}</p>`;
    return t.aborted ? `<p class="muted">${esc(_('Stopped'))}</p>` : '';
}

/** Why no benchmark can run here, or null. */
function blocked(d) {
    if (d.password_locked)
        return _('This drive is locked with a password');
    if (d.write_protected)
        return _('The drive is write-protected, so the write tests cannot run.');
    if (!d.bench_volume)
        return errorText('no_volume');
    return d.bench_volume.enough ? null : _('A benchmark needs {size} of free space. {v} has {free}.',
        {size: fmt.bytes(5 * 2 ** 30), v: iso(d.bench_volume.root), free: fmt.bytes(d.bench_volume.free)});
}

// ------------------------------------------------------------------ live speed

/** The collector reports once a second. The dial and the curve are quicker: while a test runs
 *  they read the system's own counters of the drive, which writes nothing to it. */
const LIVE_MS = 200, LIVE_POINTS = 300;
const live = {key: null, id: null, started: 0, prev: null, read: 0, write: 0, points: [], seen: false, busy: false, timer: 0};
const runningBench = d => ['bench', 'sustain'].map(k => d?.flash_tests?.[k]).find(t => t?.running);
const peakText = () => _('Highest: {v}', {v: iso(mbs(live.points.reduce((m, p) => Math.max(m, ...p), 0)))});

/** What the dial shows of disk `d` right now, or null when no test runs. */
function liveNow(d) {
    const t = runningBench(d);
    if (!t)
        return null;
    if (live.key === d.key && live.started === t.started && live.seen)
        return {read: live.read, write: live.write};
    // no counters (yet): what the collector says
    const v = typeof t.live === 'number' ? t.live : 0, read = /_read$/.test(t.phase ?? '');
    return {read: read ? v : 0, write: read ? 0 : v};
}

/** The curve of the last minute as two areas in a 300 x 100 box, up to its highest speed; the
 *  square root keeps the slow tests of small files visible next to the fast ones. */
function curves() {
    const n = live.points.length, x = i => LIVE_POINTS - n + i, top = live.points.reduce((m, p) => Math.max(m, ...p), 1);
    return ['read', 'write'].map((_k, j) => (n < 2 ? '' : `M${x(0)} 100 ${live.points.map((p, i) => `L${x(i)} ${(100 - Math.sqrt(p[j] / top) * 68).toFixed(1)}`).join(' ')} L${x(n - 1)} 100 Z`));
}

function liveChart(d) {
    if (live.key !== d.key || !live.seen)
        return '';
    const [r, w] = curves();
    return `<div class="bn-live" dir="ltr" aria-hidden="true"><svg viewBox="0 0 ${LIVE_POINTS} 100" preserveAspectRatio="none"><path class="read" d="${r}"/><path class="write" d="${w}"/></svg>
        <small dir="auto">${esc(peakText())}</small></div>`;
}

async function sampleLive() {
    if (live.busy || document.visibilityState !== 'visible')
        return;
    live.busy = true;
    const {id, started} = live;
    const c = (await invoke('disk_io', {ids: [id]}).catch(() => null))?.[id];
    live.busy = false;
    if (live.id !== id || live.started !== started || !live.timer)
        return;
    const p = live.prev;
    live.prev = c ?? null;
    // the first sample, a gap or restarted counters: nothing to compare with
    if (!c || !p || c.t <= p.t || c.t - p.t > 2000 || c.r < p.r || c.w < p.w)
        return;
    const secs = (c.t - p.t) / 1000;
    live.read = (c.r - p.r) / 1e6 / secs;
    live.write = (c.w - p.w) / 1e6 / secs;
    live.points.push([live.read, live.write]);
    if (live.points.length > LIVE_POINTS)
        live.points.shift();
    const first = !live.seen;
    live.seen = true;
    if (first)
        return live.render();
    // only what moves: the page itself is drawn again when the collector reports
    for (const kind of ['read', 'write']) {
        const el = document.querySelector(`.scene.on-air [data-dial=${kind}]`), share = speedShare(live[kind], TOP_MBPS);
        el?.setAttribute('stroke-dasharray', dialDash(kind, share));
        el?.classList.toggle('zero', share < 0.01);
    }
    const num = document.querySelector('.scene.on-air [data-dial-num]');
    if (num)
        num.textContent = speed(Math.max(live.read, live.write));
    const [r, w] = curves(), box = document.querySelector('.bn-live');
    if (box) {
        box.querySelector('.read').setAttribute('d', r);
        box.querySelector('.write').setAttribute('d', w);
        box.querySelector('small').textContent = peakText();
    }
}

/** Called after every drawing of the page; `d` = the disk whose benchmark page is open, or null. */
export function syncLive(d, render) {
    const t = runningBench(d), id = t ? perfId(d) : null;
    if (!id) {
        clearInterval(live.timer);
        live.timer = 0;
        live.prev = null;
        return;
    }
    if (live.key !== d.key || live.started !== t.started)
        Object.assign(live, {key: d.key, started: t.started, prev: null, read: 0, write: 0, points: [], seen: false});
    Object.assign(live, {id, render});
    if (!live.timer) {
        live.timer = setInterval(sampleLive, LIVE_MS);
        sampleLive();
    }
}

// ------------------------------------------------------------------ parts of the page

function startCard(d) {
    const t = d.flash_tests?.bench, why = blocked(d);
    const seg = [[1, _('Quick')], [3, _('Standard')]].map(([n, label]) =>
        `<label><input type="radio" name="bench-runs" value="${n}" data-bench-runs ${runs === n ? 'checked' : ''} ${t?.running ? 'disabled' : ''}><span>${esc(label)}</span></label>`).join('');
    return sceneCard(benchScene(d, TOP_MBPS, speed, liveNow(d)), `<header class="ft-head">
        <div><h3>${esc(_('Benchmark'))}</h3>${t?.finished && !t.running ? `<small>${esc(fmt.ago(t.finished))}</small>` : ''}</div>
        ${why ? '' : `<span class="seg bn-seg">${seg}</span>`}
        ${t?.running ? stopBtn(d) : `<button class="btn btn-primary btn-pill" ${why || busy(d) ? 'disabled' : ''} data-req='${req({action: 'bench', type: 'bench', runs, disk: d.key})}'>${esc(_('Start test'))}<span class="btn-dot">${icon('play')}</span></button>`}</header>
      ${t?.running ? progress(t, d) : `<p class="muted ft-desc">${esc(_('Measures in a temporary file, which is deleted afterwards. Your files are not changed. For exact numbers, close other programs first.'))}</p>`}
      ${why ? `<p class="fnote warn">${icon('warning')}<span>${esc(why)}</span></p>`
        : t?.running ? '' : `<p class="fnote">${icon('info')}<span>${esc(_('Runs on {v}. On a fast SSD it writes up to about {size}.', {v: iso(d.bench_volume.root), size: iso(`${fmt.num(runs === 1 ? 25 : 65)} GB`)}))}</span></p>`}
      ${outcome(t)}`, 'bn-start');
}

/** One number of the table; `now` = the speed so far of the test that is running. */
function bar(kind, r, now = null) {
    if (typeof now === 'number') {
        return `<div class="bn-val now"><b><bdi>${esc(speed(now))}</bdi> <small>${esc(_('MB/s'))}</small></b>
        <span class="bn-bar"><i class="bn-${kind}" style="inline-size:${Math.max(2, speedShare(now, TOP_MBPS) * 100).toFixed(1)}%"></i></span></div>`;
    }
    if (!r)
        return `<div class="bn-val"><b>—</b></div>`;
    const w = Math.max(2, speedShare(r.mbps, TOP_MBPS) * 100);
    return `<div class="bn-val"><b><bdi>${esc(speed(r.mbps))}</bdi> <small>${esc(_('MB/s'))}</small></b>
        <span class="bn-bar"><i class="bn-${kind}" style="inline-size:${w.toFixed(1)}%"></i></span>
        <small class="bn-sub"><bdi>${esc(_('{n} IOPS', {n: fmt.num(r.iops)}))}</bdi> · <bdi title="${esc(_('99% of requests: {v} µs or less', {v: fmt.num(r.p99)}))}">${esc(_('{v} µs', {v: fmt.num(r.us, r.us < 100 ? 1 : 0)}))}</bdi></small></div>`;
}

function resultCard(d) {
    const t = d.flash_tests?.bench;
    if (!t?.results && !t?.running)
        return '';
    const results = t.results ?? {};
    const active = t.running ? String(t.phase ?? '') : '';
    const cell = (id, kind) => bar(kind, results[id]?.[kind], active === `${id}_${kind}` ? t.live : null);
    return `<section class="card"><header class="chart-head"><h3>${esc(_('Result'))}</h3>
        ${t.running || t.aborted ? '' : `<button class="btn btn-pill btn-ghost" data-bench-share>${icon('download')}${esc(_('Save as picture'))}</button>`}</header>
      <div class="bn-grid"><div class="bn-row bn-head"><span></span><span><i class="bn-read"></i>${esc(_('Read'))}</span><span><i class="bn-write"></i>${esc(_('Write'))}</span></div>
      ${ROWS.map(([id, name, desc]) => `<div class="bn-row ${active.startsWith(`${id}_`) ? 'on' : ''}"><span class="bn-name"><b dir="ltr">${name}</b><small>${esc(desc())}</small></span>
        ${cell(id, 'read')}${cell(id, 'write')}</div>`).join('')}</div>
      ${t.running ? '' : `<p class="muted small">${esc(_('MB/s: higher is better. µs is the average wait for one request: lower is better.'))}</p>`}</section>`;
}

/** Text of one hint of benchVerdict(). */
function hintText(n, unit) {
    const v = n.params;
    switch (n.code) {
    case 'pcie': return _('This SSD supports {max} but is connected with {now}. Another M.2 slot may be faster.', {max: iso(v.max), now: iso(v.now)});
    case 'sata': return _('This drive supports {max} but is connected with {now}. Try another SATA port or cable.', {max: iso(v.max), now: iso(v.now)});
    case 'usb2': return _('Connected through USB 2.0, which limits the speed to about 40 MB/s. Use a USB 3 port.');
    case 'hot': return _('The drive reached {t} during the test, its own warning limit. It may have slowed down to cool off.', {t: iso(fmt.temp(v.temp, unit))});
    case 'full': return _('The drive is almost full. SSDs write faster with more free space.');
    case 'slower': return _('{p} slower than its best result. Heat, a full drive or other programs can cause this.', {p: iso(pct(v.drop))});
    default: return n.code;
    }
}

function meaningCard(d, settings) {
    const t = finished(d.flash_tests?.bench);
    const v = benchVerdict(d);
    if (!t || !v)
        return '';
    const unit = settings.get_string('temp-unit') || 'C';
    const rate = (title, desc, r) => (r ? `<div class="bn-rate"><span><b>${esc(title)}</b><small>${esc(desc)}</small></span><span class="badge badge-${lvl(RATING[r][1])}">${esc(RATING[r][0]())}</span></div>` : '');
    const c = t.copy;
    const secs50 = c?.large > 0 ? 50e3 / c.large : 0;
    return `<section class="card"><header class="chart-head"><h3>${esc(_('What this means'))}</h3></header>
      <div class="bn-rates">${rate(_('System, apps and games'), _('Many small reads'), v.everyday)}
        ${rate(_('Videos, backups and other large files'), _('Long reads and writes'), v.large)}</div>
      ${v.hints.length ? `<div class="issues">${v.hints.map(n => `<div class="issue issue-warn">${icon('warning')}<span>${esc(hintText(n, unit))}</span></div>`).join('')}</div>` : ''}
      <div class="kv-grid">${kv(_('Copy one large file'), mbs(c?.large))}${kv(_('Copy many small files'), mbs(c?.small))}
        ${kv(_('Time to copy 50 GB of large files'), secs50 ? took(secs50) : null)}
        ${kv(_('Highest temperature'), typeof t.temp_max === 'number' ? fmt.temp(t.temp_max, unit) : null)}
        ${kv(_('Written by the test'), t.written ? fmt.bytes(t.written) : null)}${kv(_('Duration'), took(t.seconds))}</div></section>`;
}

function sustainCard(d) {
    const t = d.flash_tests?.sustain, vol = d.bench_volume;
    const can = !blocked(d) && vol.sustain > 0;
    if (!can && !t)
        return '';
    const s = finished(t);
    const size = iso(fmt.bytes(vol?.sustain ?? 0));
    const confirm = _('This writes up to {size} to {v} and deletes it afterwards. Your files are not changed, but writing wears an SSD a little, so run it only when you need it. Start the test?', {size, v: iso(vol?.root ?? '—')});
    let text = '';
    if (s && s.cache_bytes)
        text = _('The first {size} go to a fast cache. After that, the drive writes at {v}.', {size: iso(fmt.bytes(s.cache_bytes)), v: iso(mbs(s.steady))});
    else if (s && typeof s.steady === 'number')
        text = _('No slowdown while writing {size}.', {size: iso(fmt.bytes(s.written))});
    return `<section class="card"><header class="ft-head"><span class="ft-icon">${icon('lh-write-symbolic')}</span>
        <div><h3>${esc(_('Sustained write'))}</h3>${t?.finished && !t.running ? `<small>${esc(fmt.ago(t.finished))}</small>` : ''}</div>
        ${t?.running ? stopBtn(d) : `<button class="btn btn-pill btn-ghost" ${!can || busy(d) ? 'disabled' : ''} data-req='${req({action: 'bench', type: 'sustain', disk: d.key})}' data-confirm="${esc(confirm)}">${esc(_('Start test'))}<span class="btn-dot">${icon('play')}</span></button>`}</header>
      ${t?.running ? progress(t, d) : s ? '' : `<p class="muted ft-desc">${esc(_('Most SSDs write quickly only until their cache is full. This long write shows the speed that remains for big copies.'))}</p>`}
      ${outcome(t)}
      ${text ? `<div class="issue issue-${s.cache_bytes ? 'unknown' : 'good'}">${icon(s.cache_bytes ? 'info' : 'ok')}<span>${esc(text)}</span></div>` : ''}
      ${t?.map?.length ? speedMap({map: t.map, median_mbps: 0}, _('Write speed along the test'), t.map.length) : ''}
      ${s ? `<div class="kv-grid">${kv(_('Speed at the start'), mbs(s.fast))}${kv(_('Write speed after the cache'), s.cache_bytes ? mbs(s.steady) : null)}
        ${kv(_('Average speed'), mbs(s.avg))}${kv(_('Written'), fmt.bytes(s.written))}</div>` : ''}</section>`;
}

function historyCard(d) {
    const log = (d.test_log ?? []).filter(e => e.type === 'bench').sort((a, b) => (b.at ?? 0) - (a.at ?? 0));
    if (!log.length)
        return '';
    const drop = benchTrend(d.test_log);
    const cell = p => `<td class="nowrap"><bdi>${esc(`${speed(p?.[0])} / ${speed(p?.[1])}`)}</bdi></td>`;
    return `<section class="card"><header class="chart-head"><h3>${esc(_('Earlier results'))}</h3>
        <small class="${drop >= 25 ? 't-warn' : ''}">${esc([`${_('Read')} / ${_('Write')} (${iso(_('MB/s'))})`, drop === null ? '' : drop > 5 ? _('{p} slower than its best', {p: pct(drop)}) : _('As fast as before')].filter(Boolean).join(' · '))}</small></header>
      <div class="table-wrap"><table class="table"><thead><tr><th>${esc(_('Date'))}</th>${ROWS.map(r => `<th><bdi>${r[1]}</bdi></th>`).join('')}</tr></thead><tbody>
      ${log.map(e => `<tr><td class="nowrap">${esc(e.at ? when(e.at) : '—')}</td>${ROWS.map(r => cell(e[r[0]])).join('')}</tr>`).join('')}</tbody></table></div></section>`;
}

/** The whole tab (without the head of the page). */
export function benchBody(d, settings) {
    return `<div class="bn">${startCard(d)}${resultCard(d)}${meaningCard(d, settings)}${sustainCard(d)}${historyCard(d)}</div>`;
}

// ------------------------------------------------------------------ picture

/** Draws the result on a canvas and saves it as a PNG in the Downloads folder. */
export async function shareBench(d, settings) {
    const t = finished(d.flash_tests?.bench);
    if (!t)
        return;
    const W = 1200, H = 760, P = 56, rtl = isRtl();
    const cv = Object.assign(document.createElement('canvas'), {width: W, height: H});
    const g = cv.getContext('2d');
    const family = getComputedStyle(document.body).fontFamily;
    const font = (px, weight = 400) => (g.font = `${weight} ${px}px ${family}`);
    const text = (s, x, y, color, align = 'left', dir = rtl ? 'rtl' : 'ltr') => {
        g.fillStyle = color;
        g.textAlign = align;
        g.direction = dir;
        g.fillText(s, x, y);
    };
    const [start, end, a0, a1] = rtl ? [W - P, P, 'right', 'left'] : [P, W - P, 'left', 'right'];
    g.fillStyle = '#0E0E10';
    g.fillRect(0, 0, W, H);
    font(38, 700);
    // the model, not the name the user gave the disk: the picture is for others
    text(d.model ?? displayName(settings, d), start, 84, '#fff', a0);
    font(22);
    text([d.capacity ? fmt.bytes(d.capacity) : null, fmt.kindLabel(d), when(t.finished)].filter(Boolean).map(iso).join('  ·  '), start, 122, '#9496A0', a0);
    const col = [430, 820].map(x => (rtl ? W - x : x)), wide = 324;
    font(20, 600);
    text(_('Read'), col[0], 186, '#D4F25A', a0);
    text(_('Write'), col[1], 186, '#9C8CFF', a0);
    ROWS.forEach(([id, name], i) => {
        const y = 250 + i * 108;
        font(24, 600);
        text(name, start, y, '#fff', a0, 'ltr');
        ['read', 'write'].forEach((k, j) => {
            const r = t.results?.[id]?.[k];
            font(40, 300);
            text(r ? _('{v} MB/s', {v: speed(r.mbps)}) : '—', col[j], y, '#fff', a0);
            if (!r)
                return;
            const w = Math.max(6, Math.min(1, Math.log10(1 + r.mbps) / Math.log10(1 + TOP_MBPS)) * wide);
            const box = (width, color) => {
                g.fillStyle = color;
                g.fillRect(rtl ? col[j] - width : col[j], y + 18, width, 8);
            };
            box(wide, 'rgba(255,255,255,0.09)');
            box(w, j ? '#9C8CFF' : '#D4F25A');
            font(17);
            text(`${iso(_('{n} IOPS', {n: fmt.num(r.iops)}))}  ·  ${iso(_('{v} µs', {v: fmt.num(r.us, r.us < 100 ? 1 : 0)}))}`, col[j], y + 52, '#9496A0', a0);
        });
    });
    font(18);
    if (t.copy)
        text(`${_('Copy one large file')}: ${iso(mbs(t.copy.large))}  ·  ${_('Copy many small files')}: ${iso(mbs(t.copy.small))}`, start, 692, '#ECEDEF', a0);
    text('Disk Guardian', end, 722, '#D4F25A', a1, 'ltr');
    try {
        const blob = await new Promise(ok => cv.toBlob(ok, 'image/png'));
        const data = Array.from(new Uint8Array(await blob.arrayBuffer()));
        const day = new Date(t.finished * 1000).toISOString().slice(0, 10);
        const path = await invoke('save_file', {name: `Disk Guardian ${d.model ?? ''} ${day}`.replace(/\s+/g, ' '), data});
        toast(_('Saved: {path}', {path: iso(String(path).replace(/-/g, '\u2011').replace(/[\\/]/g, '$&\u200b'))}), 'good');
    } catch (e) {
        toast(String(e), 'warn');
    }
}
