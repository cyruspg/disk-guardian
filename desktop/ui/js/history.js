// The long-term SMART history of one disk: health score, temperature, data written, hours of use
// and error counters over months and years. The collector writes the lines (smartlog.rs), the
// numbers are worked out in lib/normalize.js.
import {_, isRtl, fmt, invoke, esc, icon} from './common.js';
import {getLanguageTag} from '../lib/i18n.js';
import {smartHistory, historyNow, historyChanges, historyGrowth, lifeEstimate} from '../lib/normalize.js';

const DAY = 86400;
/** more points than this are put together: the plot is a few hundred pixels wide */
const MAX_POINTS = 240;
const RANGES = {30: () => _('30 days'), 365: () => _('1 year'), all: () => _('All')};
const ERROR_NAMES = {
    reallocated: 'Reallocated sectors', pending: 'Pending sectors', offline_uncorrectable: 'Uncorrectable sectors',
    reported_uncorrect: 'Reported uncorrectable errors', media_errors: 'Media errors', grown_defects: 'Grown defects',
    scsi_uncorrected: 'Uncorrected errors', end_to_end_errors: 'End-to-end errors', spin_retry: 'Spin-up retries', crc_errors: 'CRC errors (cable)',
};
const COLORS = ['var(--volt)', '#9C8CFF', '#FF8A5B', '#5BC8FF'];

/** key -> {stamp, busy, points, failed} */
const cache = new Map();
let metric = 'health', range = '30';
let redraw = () => {}, tempUnit = 'C';
/** what the plot shows, for the read-out under the pointer: [{x, title, rows: [[color, name, text]], y: [..]}] */
let shown = [];
let hoverF = null;

async function load(d) {
    // read again after every SMART reading: it may have added a line
    const stamp = `${d.smart_since}:${d.smart_checked}`, c = cache.get(d.key) ?? {points: null};
    if (c.busy || c.stamp === stamp)
        return;
    cache.set(d.key, Object.assign(c, {stamp, busy: true}));
    try {
        c.points = smartHistory(d, await invoke('smart_history', {key: d.key}));
        c.failed = false;
    } catch {
        c.failed = true;
    }
    c.busy = false;
    redraw();
}

// ------------------------------------------------------------------ numbers

const date = (t, opts) => new Date(t * 1000).toLocaleDateString(getLanguageTag(), opts);
const fullDate = t => date(t, {dateStyle: 'medium'});
const temp = v => fmt.temp(v, tempUnit, true);
const hours = v => fmt.num(v, v > 0 && v < 10 ? 1 : 0);

/** A round top for the value axis and its four grid steps. */
function axis(max, whole = false) {
    if (!(max > 0))
        return 4;
    const e = 10 ** Math.floor(Math.log10(max / 4));
    const step = [1, 2, 2.5, 5, 10].map(m => m * e).find(v => v * 4 >= max * 0.999);
    return Math.max(whole ? Math.ceil(step) : step, whole ? 1 : 0) * 4;
}

/** The same for bytes: round in the unit the number is shown in. */
function byteAxis(max) {
    const u = 1000 ** Math.max(0, Math.floor(Math.log10(Math.max(1, max)) / 3));
    return axis(max / u) * u;
}

/** "80 GB" rather than "80.0 GB", in the digits of any language. */
const axisBytes = v => (v ? fmt.bytes(v).replace(/([.,/٫])[0٠۰०]+(?=\D|$)/, '') : fmt.num(0));

/** Puts neighbouring points together: nothing bad gets lost (lowest score, widest temperatures, last counters). */
function thin(points) {
    const n = Math.ceil(points.length / MAX_POINTS);
    if (n < 2)
        return points;
    const out = [];
    for (let i = 0; i < points.length; i += n) {
        const g = points.slice(i, i + n), t = g.filter(p => p.temp), s = g.map(p => p.score).filter(Number.isFinite);
        out.push({...g.at(-1), score: s.length ? Math.min(...s) : null,
            temp: t.length ? [Math.min(...t.map(p => p.temp[0])), Math.max(...t.map(p => p.temp[1]))] : null});
    }
    return out;
}

// ------------------------------------------------------------------ plot

/** Dates under the plot, as many as fit. */
function dates(t0, t1) {
    const long = t1 - t0 > 300 * DAY, n = Math.min(4, Math.max(1, Math.round((t1 - t0) / DAY)));
    return Array.from({length: n + 1}, (_x, i) => {
        const text = date(t0 + (t1 - t0) * i / n, long ? {month: 'short', year: 'numeric'} : {day: 'numeric', month: 'short'});
        return `<span class="${i === 0 ? 'start' : i === n ? 'end' : ''} ${i % 2 ? 'odd' : ''}" style="--x:${(i / n).toFixed(4)}">${esc(text)}</span>`;
    }).join('');
}

function frame(shapes, labels, t0, t1) {
    return `<div class="plot v2 hist-plot"><svg viewBox="0 0 300 100" preserveAspectRatio="none" aria-hidden="true">
        <g class="pg">${labels.map(([y]) => `<line x1="0" x2="300" y1="${y}" y2="${y}"/>`).join('')}</g>${shapes}</svg>
      <div class="plot-y" dir="ltr">${labels.map(([y, t]) => `<span style="top:${y}%"><bdi>${esc(t)}</bdi></span>`).join('')}</div>
      <div class="plot-x">${dates(t0, t1)}</div><div class="plot-hover">${hoverHtml()}</div></div>`;
}

const grid = (lo, hi, text) => [1, 0.75, 0.5, 0.25, 0].map(f => [100 - f * 100, text(lo + (hi - lo) * f)]);

/** Lines over time. series: [{color, name, values, low, step}]; low = the lower edge of a band. */
function linePlot(points, series, lo, hi, axisText, text) {
    const t0 = points[0].t, t1 = points.at(-1).t;
    const x = t => (t1 > t0 ? (t - t0) / (t1 - t0) : 0), y = v => 100 - Math.max(0, Math.min(1, (v - lo) / (hi - lo))) * 100;
    const shapes = series.map(({color, values, low, step}) => {
        const p = points.map((q, i) => [x(q.t) * 300, values[i], low?.[i]]).filter(q => Number.isFinite(q[1]));
        if (!p.length)
            return '';
        const trace = (list, k) => list.map((q, i) => `${i ? (step ? `H${q[0].toFixed(1)}V` : `L${q[0].toFixed(1)} `) : `M${q[0].toFixed(1)} `}${y(q[k]).toFixed(1)}`).join('');
        const line = trace(p, 1);
        const area = low ? `${line}${trace([...p].reverse(), 2).replace('M', 'L')}Z` : `${line}V100H${p[0][0].toFixed(1)}Z`;
        return `<g style="--c:${color}"><path class="ha${low ? ' band' : ''}" d="${area}"/><path class="hl" d="${line}" vector-effect="non-scaling-stroke"/>
            ${low ? `<path class="hl low" d="${trace(p, 2)}" vector-effect="non-scaling-stroke"/>` : ''}</g>`;
    }).join('');
    shown = points.map((q, i) => ({
        x: x(q.t), title: q.now ? _('Now') : fullDate(q.t),
        rows: series.filter(s => Number.isFinite(s.values[i])).map(s => [s.color, s.name, text(s.values[i], s.low?.[i]), y(s.values[i])]),
    })).filter(q => q.rows.length);
    return frame(shapes, grid(lo, hi, axisText), t0, t1);
}

function barPlot(bars, days, name, hi, axisText, text) {
    const w = 300 / bars.length, gap = Math.min(w * 0.25, 3);
    const shapes = `<g style="--c:var(--volt)">${bars.map((b, i) => {
        const h = Math.min(1, b.v / hi) * 100;
        return h > 0 ? `<rect class="hb" x="${(i * w + gap / 2).toFixed(2)}" width="${(w - gap).toFixed(2)}" y="${(100 - Math.max(h, 0.8)).toFixed(1)}" height="${Math.max(h, 0.8).toFixed(1)}"/>` : '';
    }).join('')}</g>`;
    shown = bars.map((b, i) => ({
        x: (i + 0.5) / bars.length, title: days > 1 && i + 1 < bars.length ? `${fullDate(b.t)} – ${fullDate(bars[i + 1].t - DAY / 2)}` : fullDate(b.t),
        rows: [['var(--volt)', name, text(b.v), 100 - Math.min(1, b.v / hi) * 100]],
    }));
    return frame(shapes, grid(0, hi, axisText), bars[0].t, bars.at(-1).t);
}

function hoverHtml() {
    if (hoverF === null || !shown.length)
        return '';
    const p = shown.reduce((a, b) => (Math.abs(b.x - hoverF) < Math.abs(a.x - hoverF) ? b : a));
    const x = p.x.toFixed(4);
    return `<i class="ph-line" style="--x:${x}"></i>${p.rows.map(r => `<i class="ph-dot" style="--c:${r[0]};--x:${x};--y:${(r[3] / 100).toFixed(4)}"></i>`).join('')}
      <div class="ph-tip ${p.x > 0.55 ? 'flip' : ''}" style="--x:${x}"><small>${esc(p.title)}</small>
        ${p.rows.map(r => `<span><i style="background:${r[0]}"></i>${esc(r[1])}<b><bdi>${esc(r[2])}</bdi></b></span>`).join('')}</div>`;
}

const paintHover = () => document.querySelectorAll('.hist-plot .plot-hover').forEach(e => { e.innerHTML = hoverHtml(); });

// ------------------------------------------------------------------ how long an SSD lasts

const withNow = (d, points) => {
    const now = historyNow(d), last = points.at(-1);
    return now && (!last || now.t > last.t) ? [...points, {...now, now: true}] : points;
};

/** "≈ 6 years", "5–8 years", "≈ 9 months"; the browser knows the plurals of every language. */
function timeLeft({low, high}) {
    const [unit, days] = low < 2 * 365.25 ? ['month', 30.44] : ['year', 365.25];
    const a = Math.max(1, Math.round(low / days)), b = Math.max(a, Math.round(high / days));
    const text = n => new Intl.NumberFormat(getLanguageTag(), {style: 'unit', unit, unitDisplay: 'long'}).format(n);
    return b > 2 && b > a * 1.3 ? `${fmt.num(a)}–${text(b)}` : `≈ ${text(Math.round((a + b) / 2))}`;
}

/** The life estimate of disk `d` as texts: {time, bytes, note}, each may be empty; null for a disk without one. */
export function lifeTexts(d, render) {
    if (d.smart_since) {
        redraw = render;
        load(d);
    }
    const e = lifeEstimate(d, withNow(d, cache.get(d.key)?.points ?? []));
    return e && {
        time: e.state === 'more' ? _('More than 10 years') : e.state === 'time' ? timeLeft(e) : '',
        bytes: e.bytes ? `≈ ${axisBytes(Number(e.bytes.toPrecision(2)))}` : '',
        note: e.state === 'spent' ? _('The write endurance it was built for is used up. It may go on working, but replace it soon.')
            : e.state === 'new' ? _('Too new for an estimate: less than 1% is used up.')
                : e.state === 'wait' ? _('The time left can be worked out after a week of use.')
                    : _('Worked out from its use since {date}. This is about wear only: a drive can also fail for other reasons, so keep a backup.', {date: fullDate(e.since)}),
    };
}

/** The last changes of the error counters as [date, text, level], for the report. */
export function changeTexts(d, max = 8) {
    return historyChanges(cache.get(d.key)?.points ?? []).slice(0, max).map(c => [fullDate(c.t),
        c.key === 'smart' ? _('The drive reports that it is failing') : `${_(ERROR_NAMES[c.key])}: ${fmt.num(c.from)} ${isRtl() ? '←' : '→'} ${fmt.num(c.to)}`,
        c.key === 'smart' ? 'critical' : 'warning']);
}

// ------------------------------------------------------------------ the views

const figure = (label, value, cls = '') => `<div class="hist-fig ${cls}"><span>${esc(label)}</span><b><bdi>${esc(value)}</bdi></b></div>`;
const finite = list => list.filter(Number.isFinite);
const empty = text => `<p class="empty">${esc(text)}</p>`;

const VIEWS = {
    health: {
        name: () => _('Health score'), has: p => p.some(x => Number.isFinite(x.score)),
        body(points) {
            const p = thin(points), s = finite(points.map(x => x.score));
            return `<div class="hist-figs">${figure(_('Now'), fmt.num(s.at(-1)))}${figure(_('Lowest'), fmt.num(Math.min(...s)))}${figure(_('Change'), delta(s.at(-1) - s[0]))}</div>
              ${linePlot(p, [{color: COLORS[0], name: _('Health score'), values: p.map(x => x.score), step: true}], 0, 100, v => fmt.num(v), v => fmt.num(v))}`;
        },
    },
    life: {
        name: () => _('Life remaining'), has: p => p.some(x => Number.isFinite(x.life)),
        body(points, d) {
            const p = thin(points), e = lifeTexts(d, redraw);
            return `<div class="hist-figs">${figure(_('Now'), fmt.percent(d.life_remaining))}${e?.time ? figure(_('Estimated time left'), e.time) : ''}${e?.bytes ? figure(_('Can still be written'), e.bytes) : ''}</div>
              ${linePlot(p, [{color: COLORS[0], name: _('Life remaining'), values: p.map(x => x.life), step: true}], 0, 100, v => fmt.percent(v), v => fmt.percent(v))}
              ${e ? `<p class="muted small">${esc(e.note)}</p>` : ''}`;
        },
    },
    temp: {
        name: () => _('Temperature'), has: p => p.some(x => x.temp),
        body(points) {
            const p = thin(points.filter(x => x.temp)), lo = Math.min(...p.map(x => x.temp[0])), hi = Math.max(...p.map(x => x.temp[1]));
            const a = Math.floor((lo - 2) / 10) * 10, b = Math.max(a + 20, Math.ceil((hi + 2) / 10) * 10);
            return `<div class="hist-figs">${figure(_('Lowest'), temp(lo))}${figure(_('Highest'), temp(hi))}</div>
              ${linePlot(p, [{color: COLORS[2], name: _('Temperature'), values: p.map(x => x.temp[1]), low: p.map(x => x.temp[0])}], a, b, temp, (v, l) => (l === v ? temp(v) : `${temp(l)} – ${temp(v)}`))}`;
        },
    },
    written: {
        name: () => _('Data written'), has: p => p.some(x => x.written > 0),
        body: points => growth(points, 'written', _('Data written'), byteAxis, axisBytes, v => fmt.bytes(v)),
    },
    usage: {
        name: () => _('Power-on hours'), has: p => p.some(x => Number.isFinite(x.poh)),
        body: points => growth(points, 'poh', _('Power-on hours'), m => axis(m), hours, v => fmt.hours(v)),
    },
    errors: {
        name: () => _('Errors'), has: p => p.some(x => Object.keys(x.errors).length),
        body(points) {
            const changes = historyChanges(points), keys = [...new Set(points.flatMap(p => Object.keys(p.errors).filter(k => p.errors[k] > 0)))];
            const name = k => _(ERROR_NAMES[k]);
            if (!keys.length && !changes.length)
                return `<div class="hist-ok">${icon('ok')}<span>${esc(_('No errors in this period.'))}</span></div>`;
            // the counters that moved come first; more than four lines cannot be told apart
            const moved = new Set(changes.map(c => c.key));
            const top = keys.sort((a, b) => moved.has(b) - moved.has(a)).slice(0, COLORS.length);
            const p = thin(points), hi = axis(Math.max(1, ...p.flatMap(x => top.map(k => x.errors[k] ?? 0))), true);
            const list = changes.slice(0, 12).map(c => `<li><span>${esc(fullDate(c.t))}</span><b>${esc(c.key === 'smart' ? _('The drive reports that it is failing') : name(c.key))}</b>
                ${c.key === 'smart' ? '' : `<em class="${c.to > c.from ? 'up' : ''}"><bdi>${esc(fmt.num(c.from))}</bdi> ${icon('next')} <bdi>${esc(fmt.num(c.to))}</bdi></em>`}</li>`).join('');
            return `${top.length ? `<div class="hist-legend">${top.map((k, i) => `<span><i style="background:${COLORS[i]}"></i>${esc(name(k))} <b><bdi>${esc(fmt.num(points.at(-1).errors[k] ?? 0))}</bdi></b></span>`).join('')}</div>
              ${linePlot(p, top.map((k, i) => ({color: COLORS[i], name: name(k), values: p.map(x => x.errors[k]), step: true})), 0, hi, v => fmt.num(v), v => fmt.num(v))}` : ''}
              <h4>${esc(_('What changed'))}</h4>${list ? `<ul class="hist-changes">${list}</ul>` : `<p class="muted small">${esc(_('These numbers did not change in this period.'))}</p>`}`;
        },
    },
};

const delta = v => (v > 0 ? `+${fmt.num(v)}` : v < 0 ? `−${fmt.num(-v)}` : fmt.num(0));

/** How much a counter grew per day, or per week / month over long times. */
function growth(points, field, name, top, axisText, text) {
    const span = (points.at(-1).t - points[0].t) / DAY, days = span > 730 ? 30 : span > 90 ? 7 : 1;
    const bars = historyGrowth(points, field, days), sum = bars.reduce((s, b) => s + b.v, 0);
    if (!bars.length)
        return empty(_('No history yet'));
    return `<div class="hist-figs">${figure(_('In this period'), text(sum))}${figure(_('Average per day'), text(sum / Math.max(1, span)))}
        <small>${esc(days === 1 ? _('Per day') : days === 7 ? _('Per week') : _('Per 30 days'))}</small></div>
      ${barPlot(bars, days, name, top(Math.max(...bars.map(b => b.v))) || 1, axisText, text)}`;
}

// ------------------------------------------------------------------ card

/** The history card of disk `d`; empty for a disk without one. `render` draws the page again. */
export function historyCard(d, unit, render) {
    if (!d.smart_since)
        return '';
    redraw = render;
    tempUnit = unit;
    load(d);
    shown = [];
    const c = cache.get(d.key), head = extra => `<header class="chart-head"><h3>${esc(_('History'))}</h3>${extra}</header>`;
    const wrap = (html, extra = '') => `<section class="card hist">${head(extra)}${html}</section>`;
    if (!c.points)
        return wrap(empty(c.failed ? _('The history could not be read.') : _('Loading…')));
    const all = withNow(d, c.points);
    const since = _('SMART history has been recorded since {date}.', {date: fullDate(d.smart_since)});
    if (new Set(all.map(p => new Date(p.t * 1000).toDateString())).size < 2)
        return wrap(`<div class="hist-wait">${icon('lh-clock-symbolic')}<p>${esc(since)} ${esc(_('The charts start tomorrow, when there are two days to compare.'))}</p></div>`);
    const end = all.at(-1).t, from = range === 'all' ? 0 : end - Number(range) * DAY;
    let points = all.filter(p => p.t >= from);
    if (points.length < 2)
        points = all.slice(-2);
    const usable = Object.keys(VIEWS).filter(k => VIEWS[k].has(all));
    const cur = usable.includes(metric) ? metric : usable[0];
    if (!cur)
        return wrap(empty(_('No history yet')));
    const span = (end - all[0].t) / DAY;
    // only the ranges that make a difference
    const ranges = Object.keys(RANGES).filter(r => r === 'all' || Number(r) < span);
    const on = ranges.includes(range) ? range : 'all';
    const changed = historyChanges(points).length;
    const seg = ranges.length > 1 ? `<div class="filters small" role="group">${ranges.map(r => `<button data-hist-range="${r}" class="${r === on ? 'on' : ''}" aria-pressed="${r === on}">${esc(RANGES[r]())}</button>`).join('')}</div>` : '';
    return wrap(`<div class="filters small hist-tabs" role="group" aria-label="${esc(_('History'))}">${usable.map(k =>
        `<button data-hist="${k}" class="${k === cur ? 'on' : ''}" aria-pressed="${k === cur}">${esc(VIEWS[k].name())}${k === 'errors' && changed ? `<i class="hist-badge">${esc(fmt.num(changed))}</i>` : ''}</button>`).join('')}</div>
      ${VIEWS[cur].has(points) ? VIEWS[cur].body(points, d) : empty(_('No history yet'))}
      <p class="muted small">${esc(since)}</p>`, seg);
}

/** Clicks and the pointer, once for the whole page (the card is drawn again all the time). */
export function initHistory() {
    document.addEventListener('click', e => {
        const b = e.target.closest?.('[data-hist], [data-hist-range]');
        if (!b)
            return;
        if (b.dataset.hist)
            metric = b.dataset.hist;
        else
            range = b.dataset.histRange;
        hoverF = null;
        const sel = b.dataset.hist ? `[data-hist="${metric}"]` : `[data-hist-range="${range}"]`;
        redraw();
        document.querySelector(sel)?.focus({preventScroll: true});
    });
    document.addEventListener('pointermove', e => {
        const plot = e.target.closest?.('.hist-plot');
        if (!plot) {
            if (hoverF !== null) {
                hoverF = null;
                paintHover();
            }
            return;
        }
        const r = plot.querySelector('svg').getBoundingClientRect();
        const f = Math.max(0, Math.min(1, (e.clientX - r.left) / r.width));
        hoverF = getComputedStyle(plot).direction === 'rtl' ? 1 - f : f;
        paintHover();
    });
}
