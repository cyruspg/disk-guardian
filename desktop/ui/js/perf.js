// Disk performance: the operating system's read / write counters of every disk, sampled once a
// second while the main window is open (perf.rs). Rates and activity are differences between
// two samples; averages and peaks cover the time the window has been watching.
import {_, fmt, invoke, esc} from './common.js';

const POINTS = 90;          // seconds of history in the charts
const PERIOD = 1000;
const PEAK_KEY = 'dg-perf-peak';

/** per OS id: {prev, hist: [{rr, wr, act}], first, sumRate, sumAct, n, peak} */
const disks = new Map();
let timer = 0;
/** ids the OS gave no counters for in the last sample */
let missing = new Set();
let idsFn = () => [];
let onTick = () => {};
const peaks = (() => {
    try {
        return JSON.parse(localStorage.getItem(PEAK_KEY)) ?? {};
    } catch {
        return {};
    }
})();

/** How the OS names a disk for its counters: the Windows disk number, else the device name. */
export function perfId(d) {
    if (Number.isInteger(d.disk_number))
        return String(d.disk_number);
    return d.name ? String(d.name).replace(/^\/dev\//, '') : null;
}

async function sample() {
    const ids = idsFn().filter(Boolean);
    if (!ids.length)
        return;
    let res;
    try {
        res = await invoke('disk_io', {ids});
    } catch {
        return;
    }
    missing = new Set(ids.filter(i => !res?.[i]));
    for (const [id, c] of Object.entries(res ?? {})) {
        let s = disks.get(id);
        if (!s) {
            s = {prev: null, hist: [], first: c, sumRate: 0, sumAct: 0, n: 0, peak: 0};
            disks.set(id, s);
        }
        const p = s.prev;
        s.prev = c;
        if (!p || c.t <= p.t)
            continue;
        const dt = (c.t - p.t) / 1000;
        // counters restart (sleep, a disk that came back): skip that step
        if (c.r < p.r || c.w < p.w) {
            s.first = c;
            continue;
        }
        const rr = (c.r - p.r) / dt, wr = (c.w - p.w) / dt;
        const act = Math.max(0, Math.min(100, (c.busy - p.busy) / (c.t - p.t) * 100));
        s.hist.push({rr, wr, act});
        if (s.hist.length > POINTS)
            s.hist.shift();
        s.sumRate += rr + wr;
        s.sumAct += act;
        s.n++;
        s.peak = Math.max(s.peak, rr + wr);
        if (rr + wr > (peaks[id] ?? 0)) {
            peaks[id] = rr + wr;
            try {
                localStorage.setItem(PEAK_KEY, JSON.stringify(peaks));
            } catch {}
        }
    }
    onTick();
}

/** Starts sampling `getIds()` every second while the window is visible. */
export function startPerf(getIds, tick) {
    idsFn = getIds;
    onTick = tick;
    bindHover();
    const run = () => {
        clearInterval(timer);
        timer = 0;
        if (document.visibilityState !== 'visible')
            return;
        sample();
        timer = setInterval(sample, PERIOD);
    };
    document.addEventListener('visibilitychange', () => {
        // a gap would show as one long step: start over from the next sample
        for (const s of disks.values())
            s.prev = null;
        run();
    });
    run();
}

/** Live counters of disk `d` for small read-outs (the floating widget); null when the OS has none. */
export function perfLive(d) {
    const id = perfId(d);
    const s = id ? disks.get(id) : null;
    if (!s || missing.has(id))
        return null;
    return {cur: s.hist.at(-1) ?? null, hist: s.hist, peak: s.peak};
}

// ------------------------------------------------------------------ page

const rate = v => (typeof v === 'number' ? `${fmt.bytes(v)}/s` : '—');
const pctText = v => (typeof v === 'number' ? `${fmt.num(v, v < 10 && v > 0 ? 1 : 0)} %` : '—');

/** Step for nice grid lines: 1, 2 or 5 × 10ⁿ MB/s, four of them up to the peak. */
function niceMax(maxMB) {
    if (maxMB <= 1)
        return 1;
    const raw = maxMB / 4;
    const e = 10 ** Math.floor(Math.log10(raw));
    const step = [1, 2, 2.5, 5, 10].map(m => m * e).find(v => v >= raw);
    return step * 4;
}

const MB = 1e6;
const clamp01 = v => Math.max(0, Math.min(1, v));

/** where the pointer is over the plots, 0..1 from the oldest edge; null when it is elsewhere */
let hoverF = null;
/** what the plots on screen show, for the hover read-out between two redraws */
let shown = {hist: [], top: 1};

/** [x, y] of each sample in a 300 × 100 box: the trace starts at the left edge and grows to the
 *  right as samples arrive; once the box is full it scrolls, newest on the right
 *  (right-to-left languages see it mirrored by the stylesheet). */
function xy(vals, max) {
    const n = POINTS - 1;
    return vals.map((v, i) => [i / n * 300, 100 - clamp01(v / max) * 100]);
}

/** A smooth line through the points (Catmull-Rom as cubic Béziers), kept inside the box. */
function curve(p) {
    if (!p.length)
        return '';
    const f = q => `${q[0].toFixed(1)},${q[1].toFixed(1)}`;
    if (p.length < 3)
        return `M${p.map(f).join(' L')}`;
    const cy = v => Math.max(0, Math.min(100, v));
    let d = `M${f(p[0])}`;
    for (let i = 0; i < p.length - 1; i++) {
        const p0 = p[i - 1] ?? p[i], p1 = p[i], p2 = p[i + 1], p3 = p[i + 2] ?? p2;
        const c1 = [p1[0] + (p2[0] - p0[0]) / 6, cy(p1[1] + (p2[1] - p0[1]) / 6)];
        const c2 = [p2[0] - (p3[0] - p1[0]) / 6, cy(p2[1] - (p3[1] - p1[1]) / 6)];
        d += ` C${f(c1)} ${f(c2)} ${f(p2)}`;
    }
    return d;
}

/** Seconds-ago labels under a plot, at the newest sample and every 30 s before it. */
function timeLabels(len) {
    if (!len)
        return '';
    const n = POINTS - 1, now = Date.now() / 1000, out = [];
    for (let ago = 0; ago <= n; ago += 30) {
        const i = len - 1 - ago;
        if (i < 0)
            break;
        out.push(`<span class="${i / n > 0.9 ? 'end' : i / n < 0.08 ? 'start' : ''}" style="--x:${(i / n).toFixed(4)}">${esc(ago ? fmt.ago(now - ago) : _('Now'))}</span>`);
    }
    return out.join('');
}

/**
 * One live plot: smooth lines over soft fills, a glowing dot at the newest sample of each line,
 * a dashed guide (average or peak), value and time axes, and a read-out under the pointer.
 * series: [{key, vals, max}], guide: {v, max, text} or null.
 */
function plot(kind, title, series, labels, guide, legend = '') {
    const grid = labels.map(([y]) => `<line x1="0" x2="300" y1="${y}" y2="${y}"/>`).join('');
    const vgrid = Array.from({length: 5}, (_x, i) => `<line y1="0" y2="100" x1="${(i + 1) * 50}" x2="${(i + 1) * 50}"/>`).join('');
    const defs = series.map(({key}) => `<linearGradient id="pf-${kind}-${key}" x1="0" y1="0" x2="0" y2="1">
        <stop offset="0" class="st-${key}" stop-opacity="0.38"/><stop offset="1" class="st-${key}" stop-opacity="0"/></linearGradient>`).join('');
    const shapes = series.map(({key, vals, max}) => {
        const p = xy(vals, max);
        if (!p.length)
            return '';
        const line = curve(p);
        const area = `${line} L${p.at(-1)[0].toFixed(1)},100 L${p[0][0].toFixed(1)},100 Z`;
        return `<path class="pa pa-${key}" d="${area}" fill="url(#pf-${kind}-${key})"/>
          <path class="pl pl-${key}" d="${line}" vector-effect="non-scaling-stroke"/>`;
    }).join('');
    const dots = series.map(({key, vals, max}) => {
        if (!vals.length)
            return '';
        const [x, y] = xy(vals, max).at(-1);
        return `<i class="plot-dot dot-${key}" style="--x:${(x / 300).toFixed(4)};--y:${(y / 100).toFixed(4)}"></i>`;
    }).join('');
    const g = guide && guide.v > 0 ? 100 - clamp01(guide.v / guide.max) * 100 : null;
    const len = Math.max(0, ...series.map(x => x.vals.length));
    return `<section class="card perf-chart perf-${kind}"><header class="chart-head"><h3>${esc(title)}</h3>${legend}</header>
      <div class="plot v2" data-kind="${kind}">
        <svg viewBox="0 0 300 100" preserveAspectRatio="none" aria-hidden="true">
          <defs>${defs}</defs>
          <g class="pg">${vgrid}${grid}</g>
          ${g !== null ? `<line class="guide" x1="0" x2="300" y1="${g.toFixed(1)}" y2="${g.toFixed(1)}" vector-effect="non-scaling-stroke"/>` : ''}
          ${shapes}
        </svg>
        ${g !== null ? `<span class="guide-label" style="--y:${(g / 100).toFixed(4)}"><bdi>${esc(guide.text)}</bdi></span>` : ''}
        <div class="plot-y" dir="ltr">${labels.map(([y, t]) => `<span style="top:${y}%">${esc(t)}</span>`).join('')}</div>
        <div class="plot-x">${timeLabels(len)}</div>
        ${dots}
        <div class="plot-hover">${hoverHtml(kind)}</div>
      </div></section>`;
}

/** The read-out under the pointer: a line across the plot, a dot on each trace and a small card. */
function hoverHtml(kind) {
    const {hist, top} = shown;
    if (hoverF === null || !hist.length)
        return '';
    const n = POINTS - 1;
    const i = Math.min(hist.length - 1, Math.round(hoverF * n));
    const h = hist[i];
    const x = (i / n).toFixed(4);
    const ago = hist.length - 1 - i;
    const when = ago ? fmt.ago(Date.now() / 1000 - ago) : _('Now');
    const pts = kind === 'act' ? [['act', h.act / 100]] : [['write', h.wr / MB / top], ['read', h.rr / MB / top]];
    const rows = kind === 'act'
        ? [['act', _('Disk activity'), pctText(h.act)]]
        : [['read', _('Read'), rate(h.rr)], ['write', _('Write'), rate(h.wr)]];
    return `<i class="ph-line" style="--x:${x}"></i>
      ${pts.map(([k, v]) => `<i class="ph-dot dot-${k}" style="--x:${x};--y:${(1 - clamp01(v)).toFixed(4)}"></i>`).join('')}
      <div class="ph-tip ${i / n > 0.62 ? 'flip' : ''}" style="--x:${x}"><small>${esc(when)}</small>
        ${rows.map(([k, label, v]) => `<span><i class="lg-${k}"></i>${esc(label)}<b><bdi>${esc(v)}</bdi></b></span>`).join('')}</div>`;
}

function paintHover() {
    for (const p of document.querySelectorAll('.plot.v2:not(.hist-plot)'))
        p.querySelector('.plot-hover').innerHTML = hoverHtml(p.dataset.kind);
}

/** Follows the pointer over any plot, once for the whole page (plots are redrawn every second). */
function bindHover() {
    document.addEventListener('pointermove', e => {
        const plotEl = e.target.closest?.('.plot.v2:not(.hist-plot)');
        if (!plotEl) {
            if (hoverF !== null) {
                hoverF = null;
                paintHover();
            }
            return;
        }
        const r = plotEl.querySelector('svg').getBoundingClientRect();
        let f = clamp01((e.clientX - r.left) / r.width);
        if (getComputedStyle(plotEl).direction === 'rtl')
            f = 1 - f;
        hoverF = f;
        paintHover();
    });
    document.addEventListener('pointerleave', () => {
        hoverF = null;
        paintHover();
    });
}

/** Contents of the Performance section of disk `d` (re-drawn every second). */
export function perfBody(d) {
    const id = perfId(d);
    const s = disks.get(id);
    const cur = s?.hist.at(-1);
    const hist = s?.hist ?? [];
    const c = s?.prev;
    const days = (d.power_on_hours ?? 0) / 24;
    const perDay = v => (typeof v === 'number' && days >= 1 ? fmt.bytes(v / days) : '—');
    const both = (boot, total) => [boot !== null ? `${fmt.bytes(boot)} ${_('since startup')}` : null,
        typeof total === 'number' ? `${fmt.bytes(total, d.data_approx)} ${_('in total')}` : null].filter(Boolean).join(' · ') || '—';
    const rt = d.read_test;
    const est = rt?.avg_mbps ? `${_('{v} MB/s', {v: fmt.num(rt.avg_mbps, 1)})} · ${_('Read test')}`
        : d.read_test_supported ? _('Run a read test to measure it.') : '—';
    const rows = [
        [_('Total data read'), both(c ? c.r : null, d.data_read)],
        [_('Total data written'), both(c ? c.w : null, d.data_written)],
        [_('Average reads per day'), perDay(d.data_read)],
        [_('Average writes per day'), perDay(d.data_written)],
        [_('Current transfer rate'), rate(cur ? cur.rr + cur.wr : null)],
        [_('Average transfer rate'), rate(s?.n ? s.sumRate / s.n : null)],
        [_('Maximum transfer rate'), rate(peaks[id] ?? (s ? s.peak : null))],
        [_('Current read rate'), rate(cur?.rr)],
        [_('Current write rate'), rate(cur?.wr)],
        [_('Current disk activity'), pctText(cur?.act)],
        [_('Average disk activity'), pctText(s?.n ? s.sumAct / s.n : null)],
        [_('Estimated maximum transfer rate'), est],
    ];
    if (!id || missing.has(id))
        return `<section class="card"><p class="empty">${esc(_('Live counters are not available for this disk.'))}</p></section>`;

    const peakMB = Math.max(...hist.map(h => Math.max(h.rr, h.wr) / MB), 0);
    const top = niceMax(peakMB);
    shown = {hist, top};
    const fmtMB = v => (v >= 10 || v === 0 ? fmt.num(v) : fmt.num(v, v >= 1 ? 1 : 2));
    const rateLabels = [1, 0.75, 0.5, 0.25].map(f => [100 - f * 100, fmtMB(top * f)]);
    const legend = `<span class="perf-legend"><i class="lg-read"></i>${esc(_('Read'))}<i class="lg-write"></i>${esc(_('Write'))}</span>`;
    const avgAct = hist.length ? hist.reduce((t, h) => t + h.act, 0) / hist.length : 0;
    const peakRate = Math.max(0, ...hist.map(h => Math.max(h.rr, h.wr)));
    const kpi = (key, label, value, sub) => `<div class="kpi kpi-${key}"><span class="kpi-label"><i class="lg-${key}"></i>${esc(label)}</span>
        <b class="kpi-value"><bdi>${esc(value)}</bdi></b>${sub ? `<small><bdi>${esc(sub)}</bdi></small>` : ''}</div>`;
    return `<div class="perf-kpis">
        ${kpi('read', _('Current read rate'), rate(cur?.rr), `${_('Total data read')}: ${c ? fmt.bytes(c.r) : '—'}`)}
        ${kpi('write', _('Current write rate'), rate(cur?.wr), `${_('Total data written')}: ${c ? fmt.bytes(c.w) : '—'}`)}
        ${kpi('act', _('Current disk activity'), pctText(cur?.act), `${_('Average disk activity')}: ${pctText(s?.n ? s.sumAct / s.n : null)}`)}
        ${kpi('peak', _('Maximum transfer rate'), rate(peaks[id] ?? (s ? s.peak : null)), `${_('Average transfer rate')}: ${rate(s?.n ? s.sumRate / s.n : null)}`)}
      </div>
      <div class="perf-charts">
        ${plot('rate', `${_('Transfer rate')} (MB/s)`,
            [{key: 'write', vals: hist.map(h => h.wr / MB), max: top}, {key: 'read', vals: hist.map(h => h.rr / MB), max: top}],
            rateLabels, peakRate ? {v: peakRate / MB, max: top, text: rate(peakRate)} : null, legend)}
        ${plot('act', `${_('Disk activity')} (%)`, [{key: 'act', vals: hist.map(h => h.act), max: 100}],
            [[0, '100'], [25, '75'], [50, '50'], [75, '25']], avgAct ? {v: avgAct, max: 100, text: `⌀ ${pctText(avgAct)}`} : null)}
      </div>
      <section class="card perf-info"><header class="chart-head"><h3>${esc(_('Transfer rate information'))}</h3>
        <small class="live-dot">${esc(_('Live'))}</small></header>
        <div class="perf-rows">${rows.map(([k, v]) => `<div class="perf-row"><span>${esc(k)}</span><b><bdi>${esc(v)}</bdi></b></div>`).join('')}</div></section>`;
}
