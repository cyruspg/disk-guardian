// Floating widget: the default disk at a glance and live, always on top, draggable.
// Health and temperature, what the disk is doing right now (read / write / activity, sampled
// every second like the Performance section), the lifetime figures, the counters that matter,
// free space per drive letter and any problems. Same data as the GNOME Shell extension's widget.
import {
    _, fmt, invoke, listen, loadSettings, saveSettings, applyLanguage, loadState, esc, icon, kindIcon,
    lvl, ring, sparkline, kv, tempText, displayName, currentWindow, LogicalSize, deviceName,
} from './common.js';
import {startPerf, perfId, perfLive} from './perf.js';

const MARGIN = 10; // room for the panel shadow inside the transparent window
const MB = 1e6;
let settings;
let snap = {status: 'loading', state: null};
let shown = false;

const panel = document.getElementById('panel');

const disks = () => snap.state?.disks ?? [];
const rate = v => (typeof v === 'number' ? `${fmt.bytes(v)}/s` : '—');
const pct = v => (typeof v === 'number' ? `${fmt.num(v, v > 0 && v < 10 ? 1 : 0)}%` : '—');

/** The disks picked for the widget in the settings (float-disks), that are present. */
function picked() {
    const keys = settings.get_strv('float-disks');
    return keys.map(k => disks().find(d => d.key === k)).filter(Boolean);
}

/** Two or more picked disks: the widget lists them together. */
const multi = () => (picked().length > 1 ? picked() : null);

function defaultDisk() {
    const one = picked();
    if (one.length === 1)
        return one[0];
    const key = settings.get_string('default-disk');
    return disks().find(d => d.key === key) ?? disks()[0] ?? null;
}

function header(d, compact) {
    const list = disks();
    const i = d ? list.findIndex(x => x.key === d.key) : -1;
    const sub = d ? [fmt.kindLabel(d), d.capacity ? fmt.bytes(d.capacity) : null, deviceName(d)].filter(Boolean).join(' · ') : '';
    return `<header class="wx-head">
      <span class="wx-icon lvl-${lvl(d?.health?.level)}">${icon(d ? kindIcon(d) : 'hdd')}</span>
      <div class="w-titles"><b><bdi>${esc(d ? displayName(settings, d) : _('Disk Guardian'))}</bdi></b>${!compact && sub ? `<small><bdi>${esc(sub)}</bdi></small>` : ''}</div>
      <div class="w-buttons">
        ${list.length > 1 && picked().length !== 1 ? `<button class="wx-next" data-act="next" title="${esc(_('Next disk'))}"><span>${esc(`${fmt.num(i + 1)}/${fmt.num(list.length)}`)}</span>${icon('next')}</button>` : ''}
        ${d ? `<button data-act="details" title="${esc(_('Details'))}">${icon('open')}</button>` : ''}
        <button data-act="compact" title="${esc(compact ? _('Expand') : _('Compact'))}">${icon(compact ? 'chevron-down' : 'chevron-up')}</button>
        <button data-act="close" title="${esc(_('Close'))}">${icon('close')}</button>
      </div></header>`;
}

// ------------------------------------------------------------------ live (every second)

/** Read and write over the last 90 s: two smooth lines over soft fills, newest at the end. */
function liveChart(hist) {
    const n = 89;
    const top = Math.max(1, ...hist.map(h => Math.max(h.rr, h.wr) / MB)) * 1.15;
    const path = key => {
        const p = hist.map((h, i) => [i / n * 300, 60 - Math.min(1, h[key] / MB / top) * 56]);
        if (p.length < 2)
            return ['', ''];
        const line = `M${p.map(q => `${q[0].toFixed(1)},${q[1].toFixed(1)}`).join(' L')}`;
        return [line, `${line} L${p.at(-1)[0].toFixed(1)},60 L0,60 Z`];
    };
    const [wl, wa] = path('wr');
    const [rl, ra] = path('rr');
    return `<svg class="wx-chart" viewBox="0 0 300 60" preserveAspectRatio="none" aria-hidden="true">
        <defs><linearGradient id="wx-r" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#D4F25A" stop-opacity=".35"/><stop offset="1" stop-color="#D4F25A" stop-opacity="0"/></linearGradient>
        <linearGradient id="wx-w" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#9C8CFF" stop-opacity=".35"/><stop offset="1" stop-color="#9C8CFF" stop-opacity="0"/></linearGradient></defs>
        <path d="${wa}" fill="url(#wx-w)"/><path d="${ra}" fill="url(#wx-r)"/>
        <path class="wx-lw" d="${wl}" vector-effect="non-scaling-stroke"/><path class="wx-lr" d="${rl}" vector-effect="non-scaling-stroke"/>
      </svg>`;
}

function liveHtml(d) {
    const live = d ? perfLive(d) : null;
    if (!live)
        return '';
    const cur = live.cur;
    const act = cur?.act ?? null;
    return `<section class="wx-live">
        <div class="wx-live-head"><span class="live-dot">${esc(_('Live'))}</span><small>${esc(_('Disk activity'))} <b>${esc(pct(act))}</b></small></div>
        <div class="wx-rates">
          <span><i class="lg-read"></i><small>${esc(_('Read'))}</small><b><bdi>${esc(rate(cur?.rr))}</bdi></b></span>
          <span><i class="lg-write"></i><small>${esc(_('Write'))}</small><b><bdi>${esc(rate(cur?.wr))}</bdi></b></span>
        </div>
        <span class="wx-act"><i style="inline-size:${Math.max(0, Math.min(100, act ?? 0)).toFixed(1)}%"></i></span>
        ${liveChart(live.hist)}
      </section>`;
}

function compactLive(d) {
    const cur = d ? perfLive(d)?.cur : null;
    return cur ? `<span class="wx-mini"><bdi>↓ ${esc(rate(cur.rr))}</bdi> <bdi>↑ ${esc(rate(cur.wr))}</bdi></span>` : '';
}

// ------------------------------------------------------------------ several disks

function multiLive(d, compact) {
    const cur = perfLive(d)?.cur;
    if (!cur)
        return '';
    if (compact)
        return `<bdi>↓ ${esc(rate(cur.rr))}</bdi> <bdi>↑ ${esc(rate(cur.wr))}</bdi>`;
    return `<span class="wm-rates"><span><i class="lg-read"></i><bdi>${esc(rate(cur.rr))}</bdi></span><span><i class="lg-write"></i><bdi>${esc(rate(cur.wr))}</bdi></span>
        <small>${esc(pct(cur.act))}</small></span>
      <span class="wx-act"><i style="inline-size:${Math.max(0, Math.min(100, cur.act ?? 0)).toFixed(1)}%"></i></span>`;
}

/** One row per picked disk: health, temperature and what it is doing now. */
function renderMulti(list, compact) {
    panel.innerHTML = `<header class="wx-head">
        <span class="wx-icon">${icon('hdd')}</span>
        <div class="w-titles"><b>${esc(_('{n} disks', {n: fmt.num(list.length)}))}</b>${compact ? '' : `<small>${esc(_('updated {t}', {t: fmt.ago(snap.state?.generated)}))}</small>`}</div>
        <div class="w-buttons">
          <button data-act="compact" title="${esc(compact ? _('Expand') : _('Compact'))}">${icon(compact ? 'chevron-down' : 'chevron-up')}</button>
          <button data-act="close" title="${esc(_('Close'))}">${icon('close')}</button>
        </div></header>
      <div class="wm-list ${compact ? 'compact' : ''}">${list.map((d, i) => {
          const h = d.health ?? {};
          const [tt, tl] = tempText(settings, d);
          return `<button class="wm-row" data-act="open" data-key="${esc(d.key)}" title="${esc(_('Details'))}">
            <span class="wm-top">
              <span class="wx-icon lvl-${lvl(h.level)}">${icon(kindIcon(d))}</span>
              <span class="wm-name"><b><bdi>${esc(displayName(settings, d))}</bdi></b>${compact ? '' : `<small><bdi>${esc([fmt.kindLabel(d), d.drive_letters?.join(' ')].filter(Boolean).join(' · '))}</bdi></small>`}</span>
              <span class="wx-score s-${lvl(h.level)}">${esc(typeof h.score === 'number' ? fmt.num(h.score) : '?')}</span>
              <span class="wx-ctemp t-${lvl(tl === 'ok' ? 'good' : tl)}">${esc(tt)}</span>
            </span>
            <span class="wm-live" id="wm-live-${i}">${multiLive(d, compact)}</span>
          </button>`;
      }).join('')}</div>`;
    return fit();
}

/** Redraws only the live parts, so the rest (and the scrolled value list) stays put. */
function tick() {
    const list = multi();
    if (list) {
        const compact = settings.get_boolean('float-compact');
        list.forEach((d, i) => {
            const el = panel.querySelector(`#wm-live-${i}`);
            if (el)
                el.innerHTML = multiLive(d, compact);
        });
        return;
    }
    const d = defaultDisk();
    const box = panel.querySelector('#wx-live');
    if (box) {
        const before = box.offsetHeight;
        box.innerHTML = liveHtml(d);
        if (box.offsetHeight !== before)
            fit();
    }
    const mini = panel.querySelector('#wx-mini');
    if (mini)
        mini.innerHTML = compactLive(d);
}

// ------------------------------------------------------------------ the rest (on every new state)

function allValues(d) {
    const u = settings.get_string('temp-unit') || 'C';
    const rows = [];
    for (const a of d.attributes ?? [])
        rows.push(kv(`${a.id} · ${(a.name ?? '').replace(/_/g, ' ')}`, `${fmt.num(a.value)} | ${a.raw ?? ''}`,
            {warn: 'warning', failing: 'critical'}[a.status] ?? null));
    for (const [k, v] of Object.entries(d.nvme ?? {})) {
        if (k === 'temperature_sensors' || typeof v === 'object')
            continue;
        const val = k.startsWith('data_units_') ? fmt.bytes(v * 512000) : k === 'temperature' ? fmt.temp(v, u) : fmt.num(v);
        rows.push(kv(k.replace(/_/g, ' '), val));
    }
    for (const [k, v] of Object.entries(d.scsi ?? {})) {
        if (v === null || v === undefined)
            continue;
        rows.push(kv(k.replace(/_/g, ' '), typeof v === 'object'
            ? Object.entries(v).map(([a, b]) => `${a}: ${b ?? '—'}`).join(', ') : String(v)));
    }
    return `<div class="w-all">${rows.join('') || `<p class="muted">${esc(_('No SMART attributes'))}</p>`}</div>`;
}

/** Lifetime figures as small tiles. */
function tiles(d) {
    const t = [];
    const add = (label, value, level = null) => {
        if (value !== null && value !== undefined && value !== '—')
            t.push(`<div class="wx-tile"><small>${esc(label)}</small><b class="${level ? `t-${lvl(level)}` : ''}"><bdi>${esc(value)}</bdi></b></div>`);
    };
    if (typeof d.power_on_hours === 'number')
        add(_('Power-on hours'), fmt.hours(d.power_on_hours));
    if (typeof d.usage?.today_hours === 'number')
        add(_('Today'), fmt.hours(d.usage.today_hours));
    if (typeof d.power_cycles === 'number')
        add(_('Power cycles'), fmt.num(d.power_cycles));
    if (typeof d.life_remaining === 'number')
        add(_('Life remaining'), fmt.percent(d.life_remaining), d.life_remaining <= 10 ? 'critical' : d.life_remaining <= 30 ? 'warning' : null);
    if (d.data_written)
        add(_('Data written'), fmt.bytes(d.data_written, d.data_approx));
    if (d.data_read)
        add(_('Data read'), fmt.bytes(d.data_read, d.data_approx));
    return t.length ? `<div class="wx-tiles">${t.join('')}</div>` : '';
}

/** The counters that tell about wear and damage, each tinted by whether it is clean. */
function counters(d) {
    const c = d.counters ?? {};
    const out = [];
    const [smText, , smLevel] = fmt.smartStatus(d);
    out.push(`<span class="wx-chip s-${lvl(smLevel ?? 'good')}"><small>SMART</small><b>${esc(smText)}</b></span>`);
    const add = (k, title, bad = v => v > 0) => {
        if (typeof c[k] === 'number')
            out.push(`<span class="wx-chip s-${bad(c[k]) ? 'warn' : 'good'}"><small>${esc(title)}</small><b>${esc(fmt.num(c[k]))}</b></span>`);
    };
    add('reallocated', _('Reallocated sectors'));
    add('pending', _('Pending sectors'));
    add('offline_uncorrectable', _('Uncorrectable sectors'));
    add('crc_errors', _('CRC errors (cable)'));
    add('media_errors', _('Media errors'));
    add('grown_defects', _('Grown defects'));
    if (typeof c.available_spare === 'number')
        out.push(`<span class="wx-chip s-${c.available_spare <= (c.available_spare_threshold ?? 10) ? 'crit' : 'good'}"><small>${esc(_('Available spare'))}</small><b>${esc(fmt.percent(c.available_spare))}</b></span>`);
    if (typeof c.unsafe_shutdowns === 'number')
        out.push(`<span class="wx-chip s-none"><small>${esc(_('Unsafe shutdowns'))}</small><b>${esc(fmt.num(c.unsafe_shutdowns))}</b></span>`);
    return `<div class="wx-chips">${out.join('')}</div>`;
}

/** Free space of every drive letter on the disk. */
function volumes(d) {
    const v = (d.volumes ?? []).filter(x => x.letter && x.size);
    if (!v.length)
        return '';
    return `<div class="wx-vols">${v.map(x => {
        const used = (x.size - (x.free ?? 0)) / x.size * 100;
        const lv = used >= 95 ? 'crit' : used >= 85 ? 'warn' : 'good';
        return `<div class="wx-vol"><b dir="ltr">${esc(x.letter)}</b>
          <span class="wx-vbar"><i class="s-${lv}" style="inline-size:${used.toFixed(1)}%"></i></span>
          <small><bdi>${esc(fmt.bytes(x.free))}</bdi> ${esc(_('free'))}</small></div>`;
    }).join('')}</div>`;
}

function render() {
    const d = defaultDisk();
    const compact = settings.get_boolean('float-compact');
    const expanded = settings.get_boolean('float-expanded');
    panel.classList.toggle('compact', compact);
    panel.classList.add('wx');
    panel.style.setProperty('--w-opacity', String(settings.get_int('float-opacity') / 100));
    const list = multi();
    panel.classList.toggle('wm', Boolean(list));
    if (list)
        return renderMulti(list, compact);
    const keepScroll = panel.querySelector('.w-all')?.scrollTop ?? 0;

    if (!d) {
        const msg = ['missing', 'error', 'stale'].includes(snap.status) ? _('Collector service is not running')
            : snap.status === 'loading' ? _('Loading…') : _('No disks found');
        panel.innerHTML = `${header(null, compact)}<p class="w-empty">${esc(msg)}</p>`;
        return fit();
    }
    const h = d.health ?? {};
    const t = d.temperature ?? {};
    const [tt, tl] = tempText(settings, d);
    const u = settings.get_string('temp-unit') || 'C';
    const tLvl = tl === 'ok' ? 'good' : tl;

    if (compact) {
        panel.innerHTML = `${header(d, true)}
          <div class="wx-compact">
            <span class="wx-score s-${lvl(h.level)}">${esc(typeof h.score === 'number' ? fmt.num(h.score) : '?')}</span>
            <span class="wx-ctemp t-${lvl(tLvl)}">${esc(tt)}</span>
            <span id="wx-mini">${compactLive(d)}</span>
          </div>`;
        return fit();
    }

    const issues = (h.issues ?? []).filter(i => i.severity !== 'info').slice(0, 3)
        .map(i => `<div class="issue issue-${lvl(i.severity)}">${icon(i.severity === 'critical' ? 'error' : 'warning')}<span>${esc(fmt.issueText(i, u))}</span></div>`).join('');
    const minmax = t.standby && typeof t.current !== 'number'
        ? `<span>${esc(_('Sleeping (not woken up)'))}</span>`
        : `<span>${esc(_('Min 24h'))} <b>${esc(fmt.temp(t.min_24h, u))}</b></span><span>${esc(_('Max 24h'))} <b>${esc(fmt.temp(t.max_24h, u))}</b></span>`;

    panel.innerHTML = `${header(d, false)}
      <div class="wx-hero">
        <div class="w-ringbox">${ring(h.score, h.level, 74, 8)}<span class="wx-level s-${lvl(h.level)}">${esc(fmt.levelLabel(h.level))}</span></div>
        <div class="w-tempbox">
          <span class="w-cap">${icon('lh-thermometer-symbolic')}${esc(_('Temperature'))}</span>
          <span class="w-temp t-${lvl(tLvl)}">${esc(tt)}</span>
          <span class="w-minmax wx-minmax">${minmax}</span>
        </div>
      </div>
      <div class="wx-spark">${sparkline(t.history, tLvl, 38)}<small>${esc(_('Last 24 hours'))}</small></div>
      <div id="wx-live">${liveHtml(d)}</div>
      ${issues}
      ${tiles(d)}
      ${counters(d)}
      ${volumes(d)}
      <footer class="wx-foot">
        <button class="w-toggle" data-act="expand">${esc(expanded ? _('Hide values') : _('Show all values'))}</button>
        <small>${esc(_('updated {t}', {t: fmt.ago(snap.state?.generated)}))}</small>
      </footer>
      ${expanded ? allValues(d) : ''}`;
    const all = panel.querySelector('.w-all');
    if (all)
        all.scrollTop = keepScroll;
    return fit();
}

/** Resize the transparent window to the panel, then show it (first time). */
async function fit() {
    await new Promise(r => requestAnimationFrame(r));
    const r = panel.getBoundingClientRect();
    const win = currentWindow();
    try {
        await win.setSize(LogicalSize(Math.ceil(r.width) + 2 * MARGIN, Math.ceil(r.height) + 2 * MARGIN));
        if (!shown) {
            shown = true;
            await win.show();
        }
    } catch (e) {
        console.error(e);
    }
}

function nextDisk() {
    const list = disks();
    if (!list.length)
        return;
    const cur = defaultDisk();
    const i = list.findIndex(d => d.key === cur?.key);
    saveSettings({'default-disk': list[(i + 1) % list.length].key});
}

panel.addEventListener('click', e => {
    const b = e.target.closest('[data-act]');
    if (!b)
        return;
    const act = b.dataset.act;
    if (act === 'close')
        saveSettings({'float-enabled': false});
    else if (act === 'compact')
        saveSettings({'float-compact': !settings.get_boolean('float-compact')});
    else if (act === 'expand')
        saveSettings({'float-expanded': !settings.get_boolean('float-expanded')});
    else if (act === 'next')
        nextDisk();
    else if (act === 'details')
        invoke('show_main_window', {disk: defaultDisk()?.key ?? null});
    else if (act === 'open')
        invoke('show_main_window', {disk: b.dataset.key});
});

// drag anywhere except buttons and the scrolling value list
panel.addEventListener('mousedown', e => {
    if (e.button !== 0 || settings.get_boolean('float-locked') || e.target.closest('button, .w-all'))
        return;
    currentWindow().startDragging();
});

async function refresh() {
    try {
        snap = await loadState();
    } catch {
        snap = {status: 'error', state: null};
    }
    render();
}

async function init() {
    settings = await loadSettings();
    applyLanguage(settings);
    await refresh();
    listen('state-changed', refresh);
    listen('settings-changed', e => {
        settings.o = e.payload;
        applyLanguage(settings);
        render();
    });
    // live read / write of the disk on show, once a second while the widget is visible
    startPerf(() => (multi() ?? [defaultDisk()]).filter(Boolean).map(perfId), tick);
}

init();
