// Flash drives and memory cards (no SMART): overview cards, the flash tests (quick check,
// capacity test, speed test), the read test speed map and the test history.
import {_, getLanguage, fmt, esc, icon, kv, lvl} from './common.js';
import {finished, speedClasses, flashTrend, fakeInfo} from '../lib/normalize.js';
import {fixText, modeName} from './surface.js';
import {eraseText} from './erase.js';
import {unlockText} from './unlock.js';

const pct = (v, digits = 0) => `${fmt.num(v, digits)}${getLanguage() === 'fa' ? '٪' : '%'}`;
const mbs = v => (typeof v === 'number' ? _('{v} MB/s', {v: fmt.num(v, 1)}) : null);
const req = o => esc(JSON.stringify(o));
/** A path inside translated text keeps its own direction (E:\ in Persian): first strong isolate. */
const iso = s => `\u2068${s}\u2069`;
const date = ts => new Date(ts * 1000).toLocaleDateString(getLanguage(), {dateStyle: 'medium'});

/** 9100 -> "2 h 31 min", 300 -> "5 min", 40 -> "40 s" */
export function took(secs) {
    if (!(secs > 0))
        return null;
    if (secs < 60)
        return _('{n} s', {n: fmt.num(secs)});
    const h = Math.floor(secs / 3600), m = Math.round(secs % 3600 / 60);
    return h ? _('{h} h {m} min', {h: fmt.num(h), m: fmt.num(m)}) : _('{n} min', {n: fmt.num(m)});
}

/** 480 -> "USB 2.0 · 480 Mbit/s", 5000 -> "USB 3 · 5 Gbit/s" */
export function usbSpeed(mbit) {
    const gen = mbit >= 5000 ? 'USB 3' : mbit >= 480 ? 'USB 2.0' : 'USB 1.1';
    return `${gen} · ${mbit >= 1000 ? _('{v} Gbit/s', {v: fmt.num(mbit / 1000, mbit % 1000 ? 1 : 0)}) : _('{v} Mbit/s', {v: fmt.num(mbit)})}`;
}

// ------------------------------------------------------------------ result texts

/** [text, level] of a quick check result. */
export function quickText(q) {
    switch (q.verdict) {
    case 'ok': return [q.probe === 'done' ? _('Genuine capacity: test blocks written across the whole drive all came back intact') : _('No sign of fake capacity'), 'good'];
    case 'ok_partial': return [_('Readable everywhere (the drive is empty at the start, so wrap-around was not checked)'), 'good'];
    case 'fake': return [_('Fake capacity: only about {size} of real storage', {size: fmt.bytes(q.real_bytes ?? q.wrap_at)}), 'critical'];
    case 'suspect': return [_('The end of the drive cannot be read — typical of fake capacity'), 'warning'];
    case 'errors': return [q.probe_bad ? _('{n} test blocks came back damaged: the drive has unreliable areas', {n: fmt.num(q.probe_bad)})
        : _('{n} of {m} sampled areas cannot be read', {n: fmt.num(q.failed), m: fmt.num(q.points)}), 'warning'];
    default: return ['—', null];
    }
}

/** Why the write part of the quick check did not run or went wrong, or null. */
function probeNote(q) {
    if (q.restore_failed > 0)
        return _('{n} test blocks could not be put back: check the files on the drive', {n: fmt.num(q.restore_failed)});
    switch (q.probe) {
    case 'busy': return _('Only the read check ran: the drive is in use. Close the files and windows open on it and run the check again.');
    case 'readonly': return _('Only the read check ran: the drive is write-protected.');
    case 'error': return _('The write check could not run: {e}', {e: q.probe_error ?? '—'});
    default: return null;
    }
}

/** [text, level] of a capacity test result. */
export function capacityText(c) {
    switch (c.verdict) {
    case 'ok': return [_('Genuine: {size} written and read back without errors', {size: fmt.bytes(c.written)}), 'good'];
    case 'fake': return [_('Fake capacity: only about {size} of real storage', {size: fmt.bytes(c.real_estimate)}), 'critical'];
    case 'errors': return [_('{size} of the written data came back damaged', {size: fmt.bytes(c.bad)}), 'critical'];
    case 'write_error': return [_('Writing stopped early: {e}', {e: c.write_error ?? '—'}), 'warning'];
    default: return ['—', null];
    }
}

function errorText(e) {
    if (e === 'no_volume')
        return _('This drive has no volume (drive letter / mount point) to write the test files to.');
    if (e === 'not enough free space')
        return _('Not enough free space on the drive.');
    return e;
}

/** Summary of one test history entry. */
function logText(e) {
    const t = {
        read: () => _('Read test') + ' — ' + [mbs(e.avg), e.errors ? _('{n} unreadable areas', {n: fmt.num(e.errors)}) : null,
            e.slow ? _('{n} slow areas', {n: fmt.num(e.slow)}) : null].filter(Boolean).join(' · '),
        surface: () => modeName(e.mode) + ' — ' + [mbs(e.avg), e.errors ? _('{n} unreadable areas', {n: fmt.num(e.errors)}) : _('No errors')].filter(Boolean).join(' · '),
        quickfix: () => _('Quick Fix') + ' — ' + fixText(e)[0],
        erase: () => _('Secure erase') + ' — ' + eraseText(e)[0],
        unlock: () => _('Remove a lock') + ' — ' + unlockText(e)[0],
        bench: () => _('Benchmark') + ' — ' + [[_('Read'), e.seq_q8?.[0]], [_('Write'), e.seq_q8?.[1]]].filter(x => x[1]).map(([k, v]) => `${k} ${mbs(v)}`).join(' · '),
        sustain: () => _('Sustained write') + ' — ' + [mbs(e.fast), e.cache ? mbs(e.steady) : null].filter(Boolean).join(' → '),
        quick: () => _('Quick check') + ' — ' + quickText({...e, points: e.points ?? '?', real_bytes: e.real})[0],
        fix: () => _('Repair') + ' — ' + (e.verdict === 'fixed' ? _('limited to {size} ({fs})', {size: fmt.bytes(e.size), fs: (e.fs ?? '').toUpperCase()}) : '—'),
        capacity: () => _('Capacity test') + ' — ' + capacityText({...e, real_estimate: e.real})[0],
        speed: () => _('Speed test') + ' — ' + [e.write ? `${_('Write')} ${mbs(e.write)}` : null, e.read ? `${_('Read')} ${mbs(e.read)}` : null].filter(Boolean).join(' · '),
    }[e.type];
    return t ? t() : e.type;
}

function logLevel(e) {
    if (e.type === 'quick')
        return quickText(e)[1];
    if (e.type === 'capacity')
        return capacityText(e)[1];
    if (e.type === 'fix')
        return e.verdict === 'fixed' ? 'good' : null;
    if (e.type === 'quickfix')
        return fixText(e)[1];
    if (e.type === 'erase')
        return eraseText(e)[1];
    if (e.type === 'unlock')
        return unlockText(e)[1];
    if (e.type === 'read' || e.type === 'surface')
        return e.errors ? 'critical' : e.slow > 5 ? 'warning' : 'good';
    return null;
}

// ------------------------------------------------------------------ overview cards

function stat(caption, value, sub = '', level = null) {
    return `<section class="card stat"><span class="cap">${esc(caption)}</span>
      <b class="stat-value ${level ? `t-${lvl(level)}` : ''}"><bdi>${esc(value)}</bdi></b>${sub ? `<small><bdi>${esc(sub)}</bdi></small>` : ''}</section>`;
}

/** "Real capacity" tile: the capacity test wins over the quick check. */
function realCapacity(d) {
    const q = finished(d.flash_tests?.quick), c = finished(d.flash_tests?.capacity);
    const last = [q && ['q', q], c && ['c', c]].filter(Boolean).sort((a, b) => (b[1].finished ?? 0) - (a[1].finished ?? 0));
    const fake = fakeInfo(d);
    if (fake?.limited)
        return stat(_('Real capacity'), fmt.bytes(fake.real), _('Fake, limited to its real size'), 'warning');
    if (fake)
        return stat(_('Real capacity'), fmt.bytes(fake.real), _('Fake — reports {size}', {size: fmt.bytes(d.capacity)}), 'critical');
    if (c?.verdict === 'errors')
        return stat(_('Real capacity'), _('Loses data'), capacityText(c)[0], 'critical');
    if (c?.verdict === 'ok')
        return stat(_('Real capacity'), _('Genuine'), _('Capacity test {ago}', {ago: fmt.ago(c.finished)}), 'good');
    if (q?.verdict === 'suspect' || q?.verdict === 'errors')
        return stat(_('Real capacity'), _('Suspicious'), quickText(q)[0], 'warning');
    if (last.length)
        return stat(_('Real capacity'), _('No sign of fake'), _('Quick check {ago}', {ago: fmt.ago(q.finished)}), 'good');
    return stat(_('Real capacity'), _('Not tested'), _('Run the quick check'));
}

/** Write speed after the fast cache, from the last capacity test (MB/s) or null. */
function steadyWrite(d) {
    return finished(d.flash_tests?.capacity)?.steady_mbps ?? null;
}

function speedCard(d) {
    const sp = finished(d.flash_tests?.speed);
    if (sp) {
        const cls = d.is_card ? speedClasses(sp, steadyWrite(d)) : [];
        return `<section class="card stat"><span class="cap">${esc(_('Speed (read / write)'))}</span>
          <b class="stat-value"><bdi>${esc(`${fmt.num(sp.seq_read ?? 0, 0)} / ${fmt.num(sp.seq_write ?? 0, 0)}`)}</bdi> <small>${esc(_('MB/s'))}</small></b>
          ${cls.length ? `<span class="badges">${cls.map(c => `<span class="badge badge-good" dir="ltr">${esc(c)}</span>`).join('')}</span>` : `<small>${esc(_('Speed test {ago}', {ago: fmt.ago(sp.finished)}))}</small>`}
        </section>`;
    }
    const rt = finished(d.read_test);
    return stat(_('Read speed'), rt?.avg_mbps ? mbs(rt.avg_mbps) : '—', rt?.min_mbps ? `${_('Slowest')}: ${mbs(rt.min_mbps)}` : _('Run the speed test'));
}

function usageCard(d) {
    const u = d.flash_usage;
    if (!u || !(u.written > 0 || u.connections > 0))
        return '';
    const fdw = d.capacity && u.written ? u.written / d.capacity : 0;
    const sub = [fdw >= 0.1 ? _('≈ {n} full-drive writes', {n: fmt.num(fdw, fdw < 10 ? 1 : 0)}) : null,
        u.counted_since ? _('counted since {date}', {date: date(u.counted_since)}) : null].filter(Boolean).join(' · ');
    return `<section class="card stat"><span class="cap">${esc(_('Written on this computer'))}</span>
      <b class="stat-value"><bdi>${esc(fmt.bytes(u.written ?? 0))}</bdi></b>${sub ? `<small><bdi>${esc(sub)}</bdi></small>` : ''}
      <div class="mini-kv">${kv(_('Times plugged in'), fmt.num(u.connections ?? 0))}${kv(_('First seen'), u.first_seen ? date(u.first_seen) : null)}</div></section>`;
}

function usbCard(d) {
    const u = d.usb;
    if (!u)
        return '';
    const v = u.vendor;
    const name = v?.name ?? (v?.generic ? _('Unregistered ID') : _('Unknown vendor'));
    // the translated label first: it sets the direction of the line (RTL languages)
    const sub = [v?.chip ? _('USB chip maker') : null, `${u.vid.toUpperCase()}:${(u.pid ?? '????').toUpperCase()}`, u.speed ? usbSpeed(u.speed) : null].filter(Boolean).join(' · ');
    return stat(_('USB vendor'), name, sub, v?.generic ? 'warning' : null);
}

/** Overview tiles of a flash drive (after the health card). */
export function flashCards(d, readTestSummary) {
    const ev = d.windows?.events ?? {};
    const errs = (ev.bad_blocks || 0) + (ev.controller || 0) + (ev.paging || 0) + (ev.retried || 0);
    const [rtText, rtSub, rtLevel] = readTestSummary(d);
    const win = d.windows ? stat(_('Disk errors (30 days)'), fmt.num(errs), '', errs > 0 ? (ev.bad_blocks ? 'critical' : 'warning') : 'good') : '';
    return `${realCapacity(d)}${speedCard(d)}${stat(_('Read test'), rtText, rtSub, rtLevel)}${usageCard(d)}${usbCard(d)}${win}`;
}

// ------------------------------------------------------------------ read test speed map

/** Speed along the drive, start to end: one bar per part, height = speed. */
export function speedMap(rt, label = _('Read speed along the drive'), count = 100) {
    const map = rt?.map ?? [];
    if (!map.length)
        return '';
    const vals = map.filter(v => typeof v === 'number' && v > 0);
    const max = Math.max(...vals, 1);
    const med = rt.median_mbps || [...vals].sort((a, b) => a - b)[vals.length >> 1] || 0;
    const cells = Array.from({length: count}, (_x, i) => {
        const v = map[i];
        if (v === -1)
            return `<i class="bad" style="block-size:100%" title="${esc(_('Unreadable areas'))}"></i>`;
        if (v === -2)
            return `<i class="fixed" style="block-size:100%" title="${esc(_('Repaired'))}"></i>`;
        if (typeof v !== 'number')
            return '<i class="todo"></i>';
        const cls = med && v < med / 3 ? 'slow' : '';
        return `<i class="${cls}" style="block-size:${Math.max(4, v / max * 100).toFixed(0)}%" title="${esc(mbs(v))}"></i>`;
    }).join('');
    return `<div class="smap-wrap"><div class="smap" dir="ltr" role="img" aria-label="${esc(label)}">${cells}</div>
      <div class="smap-axis" dir="ltr"><span>${esc(_('Start'))}</span><span>${esc(mbs(max))}</span><span>${esc(_('End'))}</span></div></div>`;
}

// ------------------------------------------------------------------ tests tab

function running(t, text) {
    return `<div class="running"><b>${esc(text)}</b>
      <span class="bar"><i class="fill-${t.bad || t.failed ? 'crit' : 'good'}" style="inline-size:${Number(t.progress) || 0}%"></i></span></div>`;
}

function panel(d, type, title, desc, body, opts = {}) {
    const t = d.flash_tests?.[type];
    const busy = Object.values(d.flash_tests ?? {}).some(x => x?.running) || d.read_test?.running;
    const btn = t?.running
        ? `<button class="btn btn-pill" data-req='${req({action: 'flashtest_abort', disk: d.key})}'>${icon('stop')}${esc(_('Stop'))}</button>`
        : `<button class="btn ${opts.danger ? 'btn-danger' : 'btn-primary'} btn-pill" ${busy || opts.disabled ? 'disabled' : ''} data-req='${req({action: 'flashtest', type, disk: d.key})}'
            ${opts.confirm ? `data-confirm="${esc(opts.confirm)}"` : ''} ${opts.confirmOk ? `data-confirm-ok="${esc(opts.confirmOk)}"` : ''} ${opts.danger ? 'data-confirm-danger="1"' : ''}>${esc(opts.start ?? _('Start test'))}<span class="btn-dot">${icon(opts.startIcon ?? 'play')}</span></button>`;
    return `<section class="card ftest">
        <header class="ft-head"><span class="ft-icon">${icon(opts.icon ?? 'play')}</span>
          <div><h3>${esc(title)}</h3>${t?.finished && !t.running ? `<small>${esc(fmt.ago(t.finished))}</small>` : ''}</div></header>
        <p class="muted ft-desc">${esc(desc)}</p>
        ${opts.note ? `<p class="fnote ${opts.noteWarn ? 'warn' : ''}">${icon(opts.noteWarn ? 'warning' : 'info')}<span>${esc(opts.note)}</span></p>` : ''}
        ${t?.error && !t.running ? `<p class="t-warn">${esc(errorText(t.error))}</p>` : ''}
        ${t?.aborted && !t.running ? `<p class="muted">${esc(_('Stopped'))}</p>` : ''}
        ${body(t)}
        <div class="btn-row">${btn}</div>
      </section>`;
}

const PHASE = {
    write: () => _('Writing test files…'), verify: () => _('Reading back and comparing…'),
    seq_write: () => _('Sequential write…'), seq_read: () => _('Sequential read…'),
    rnd_read: () => _('Random 4 KB reads…'), rnd_write: () => _('Random 4 KB writes…'),
};

function quickPanel(d) {
    return panel(d, 'quick', _('Quick check'),
        _('Writes small test blocks at points across the whole drive and reads them back: a fake-capacity drive loses them or returns them in the wrong place. What was at those points is saved first and put back. Takes seconds.'),
        t => {
            if (t?.running)
                return running(t, t.phase === 'probe' ? _('Writing and checking test blocks… {p}%', {p: fmt.num(t.progress ?? 0, 0)})
                    : _('Checking… {p}%', {p: fmt.num(t.progress ?? 0, 0)}));
            const q = finished(t);
            if (!q)
                return '';
            const [text, l] = quickText(q);
            const note = probeNote(q);
            return `<div class="issue issue-${lvl(l === 'good' ? 'good' : l)}">${icon(l === 'good' ? 'ok' : l === 'critical' ? 'error' : 'warning')}<span>${esc(text)}</span></div>
              ${note ? `<p class="t-warn small">${esc(note)}</p>` : ''}`;
        }, {icon: 'shield', disabled: !d.read_test_supported, start: _('Run quick check'),
            confirm: d.write_protected ? null : _('For a few seconds the drive is taken offline and test blocks are written to it; what was there is saved first and put back. Close the files open on the drive. Start the check?')});
}

/** Repair of a fake drive: one partition inside its real storage. Only after the quick
 *  check measured the real size, and until the drive is limited to it. */
function repairPanel(d) {
    const t = d.flash_tests?.fix;
    const q = finished(d.flash_tests?.quick);
    const fake = fakeInfo(d);
    const canFix = q?.verdict === 'fake' && q.real_bytes > 0 && fake && !fake.limited && !d.write_protected;
    if (!canFix && !t?.running && !(t && (t.finished ?? 0) >= (q?.finished ?? 0)))
        return '';
    const size = fmt.bytes(q?.real_bytes ?? 0);
    return panel(d, 'fix', _('Repair: limit to the real size'),
        _('Erases the drive and creates one volume of {size}, inside its real storage. The drive then works like an honest {size} drive and no longer loses data.', {size}),
        tt => {
            if (tt?.running)
                return running(tt, tt.phase === 'format' ? _('Formatting…') : _('Creating the partition…'));
            const f = finished(tt);
            if (f?.verdict === 'fixed')
                return `<div class="issue issue-good">${icon('ok')}<span>${esc(_('Done: a {size} {fs} volume. Run the capacity test to confirm it keeps all data.', {size: fmt.bytes(f.size), fs: (f.fs ?? '').toUpperCase()}))}</span></div>`;
            return '';
        }, {icon: 'warning', disabled: !canFix, danger: true, start: _('Repair'), startIcon: 'warning', confirmOk: _('Erase and repair'),
            confirm: _('Everything on the drive is deleted. It gets one new {size} volume. Copy anything you need off it first. Continue?', {size})});
}

/** Why the write tests cannot run, or null. */
function writeNote(d) {
    if (d.write_protected)
        return _('The drive is write-protected, so the write tests cannot run.');
    if (!d.test_volume)
        return _('This drive has no volume (drive letter / mount point) to write the test files to.');
    return null;
}

function capacityPanel(d) {
    const vol = d.test_volume;
    const confirm = _('The capacity test fills all free space on {v} with test files, reads them back and deletes them. Your files are not changed. If the drive is fake, files on it can be damaged: copy important files off it first. Start the test?', {v: iso(vol?.root ?? '—')});
    return panel(d, 'capacity', _('Capacity test'),
        _('Fills the free space with test data and reads all of it back: the reliable way to find fake capacity and flash that loses data. Takes a while: about the time to copy that much data twice.'),
        t => {
            if (t?.running) {
                const p = t.phase === 'verify' ? _('{a} of {b} checked', {a: iso(fmt.bytes(t.verified ?? 0)), b: iso(fmt.bytes(t.written ?? 0))})
                    : _('{a} of {b} written', {a: iso(fmt.bytes(t.written ?? 0)), b: iso(fmt.bytes(t.total ?? 0))});
                return `${running(t, `${(PHASE[t.phase] ?? PHASE.write)()} ${pct(t.progress ?? 0, 1)}`)}
                  <p class="muted">${esc(p)}${t.phase === 'verify' ? (t.read_mbps ? ` · ${esc(iso(mbs(t.read_mbps)))}` : '') : (t.write_mbps ? ` · ${esc(iso(mbs(t.write_mbps)))}` : '')}${t.bad ? ` · ${esc(_('{size} damaged', {size: iso(fmt.bytes(t.bad))}))}` : ''}</p>`;
            }
            const c = finished(t);
            if (!c)
                return '';
            const [text, l] = capacityText(c);
            return `<div class="issue issue-${lvl(l)}">${icon(l === 'good' ? 'ok' : l === 'critical' ? 'error' : 'warning')}<span>${esc(text)}</span></div>
              <div class="kv-grid">${kv(_('Written'), fmt.bytes(c.written))}${kv(_('Read back correctly'), fmt.bytes(c.ok_bytes))}
                ${kv(_('Damaged'), fmt.bytes(c.bad), c.bad ? 'critical' : null)}${kv(_('Write speed'), mbs(c.write_mbps))}
                ${kv(_('Slowest write'), mbs(c.min_write_mbps))}${kv(_('Read speed'), mbs(c.read_mbps))}
                ${kv(_('Fast cache'), c.cache_bytes ? fmt.bytes(c.cache_bytes) : c.steady_mbps ? _('None') : null)}
                ${kv(_('Write speed after the cache'), mbs(c.steady_mbps))}
                ${kv(_('Duration'), took(c.seconds))}</div>
              ${c.wmap?.length ? `<p class="cap smap-title">${esc(_('Write speed along the test'))}</p>${speedMap({map: c.wmap, median_mbps: c.wmedian_mbps}, _('Write speed along the test'), c.wmap.length)}` : ''}
              ${c.cache_bytes && c.steady_mbps ? `<p class="muted small">${esc(_('The first {size} go to a fast cache; after that the drive writes at {v}. Filming and long copies get the slower speed.', {size: fmt.bytes(c.cache_bytes), v: mbs(c.steady_mbps)}))}</p>` : ''}`;
        }, {icon: 'lh-write-symbolic', disabled: !vol || d.write_protected, confirm, start: _('Start capacity test'), noteWarn: Boolean(writeNote(d)),
            note: writeNote(d) ?? _('Uses {free} free on {v}', {free: fmt.bytes(vol.free), v: iso(vol.root)})});
}

function speedPanel(d) {
    const vol = d.test_volume;
    return panel(d, 'speed', _('Speed test'),
        _('Writes and reads a temporary 256 MB file, then measures random 4 KB reads and writes, and shows which SD speed classes the card meets. About a minute.'),
        t => {
            if (t?.running)
                return running(t, `${(PHASE[t.phase] ?? PHASE.seq_write)()} ${pct(t.progress ?? 0, 0)}`);
            const s = finished(t);
            if (!s)
                return '';
            const cls = d.is_card ? speedClasses(s, steadyWrite(d)) : [];
            return `<div class="kv-grid">${kv(_('Sequential write'), mbs(s.seq_write))}${kv(_('Sequential read'), mbs(s.seq_read))}
                ${kv(_('Random 4 KB read'), typeof s.iops_read === 'number' ? _('{n} IOPS', {n: fmt.num(s.iops_read)}) : null)}
                ${kv(_('Random 4 KB write'), typeof s.iops_write === 'number' ? _('{n} IOPS', {n: fmt.num(s.iops_write)}) : null)}</div>
              ${cls.length ? `<div class="fclass"><span class="cap">${esc(_('SD speed classes met'))}</span><span class="badges">${cls.map(c => `<span class="badge badge-good" dir="ltr">${esc(c)}</span>`).join('')}</span></div>` : ''}
              <p class="muted small">${esc(_('Measured through this computer: a USB 2.0 port or a slow card reader limits the speed.'))}</p>`;
        }, {icon: 'speed', disabled: !vol || d.write_protected, start: _('Run speed test'), note: writeNote(d), noteWarn: true});
}

function historyPanel(d) {
    const log = [...(d.test_log ?? [])].sort((a, b) => (b.at ?? 0) - (a.at ?? 0));
    if (!log.length)
        return '';
    const drop = flashTrend(d.test_log);
    return `<section class="card"><header class="chart-head"><h3>${esc(_('Test history'))}</h3>
        ${drop !== null ? `<small class="${drop >= 30 ? 't-warn' : ''}">${esc(drop > 0 ? _('{p} slower than its best', {p: pct(drop)}) : _('As fast as before'))}</small>` : ''}</header>
      <div class="table-wrap"><table class="table"><thead><tr><th>${esc(_('Date'))}</th><th>${esc(_('Result'))}</th></tr></thead><tbody>
      ${log.map(e => `<tr><td class="nowrap">${esc(e.at ? new Date(e.at * 1000).toLocaleString(getLanguage(), {dateStyle: 'medium', timeStyle: 'short'}) : '—')}</td>
        <td><span class="t-${lvl(logLevel(e) ?? 'unknown')}">●</span> ${esc(logText(e))}</td></tr>`).join('')}</tbody></table></div></section>`;
}

/** Tests of a flash drive. */
export function flashTests(d) {
    return `<div class="ftests">${quickPanel(d)}${repairPanel(d)}${capacityPanel(d)}${speedPanel(d)}</div>${historyPanel(d)}`;
}

// ------------------------------------------------------------------ confirm dialog

/** Ask before a request with data-confirm; resolves true to go ahead.
 *  The closing question of `text` becomes the title, the sentences before it the explanation
 *  (or give the `title`). With `word` the OK button works only after typing that word. With
 *  `secret` {label, length} a password is asked too, and resolves instead of true. */
export function confirmAsk(text, ok = _('Start test'), danger = false, {title: givenTitle = null, word = null, secret = null} = {}) {
    let dlg = document.getElementById('confirm-dlg');
    if (!dlg) {
        dlg = document.createElement('dialog');
        dlg.id = 'confirm-dlg';
        dlg.className = 'confirm-dlg';
        // a click on the dimmed backdrop (outside the card) cancels
        dlg.addEventListener('click', e => {
            if (e.target === dlg)
                dlg.close('no');
        });
        document.body.append(dlg);
    }
    const m = givenTitle ? [null, text, givenTitle] : String(text).trim().match(/^([\s\S]*?[.!؛;:])?\s*([^.!؛;:]*[?؟])$/);
    const [title, body] = m ? [m[2].trim(), (m[1] ?? '').trim()] : ['', String(text)];
    const tone = danger ? 'crit' : 'warn';
    dlg.dataset.tone = tone;
    dlg.innerHTML = `<form method="dialog" class="cd">
        <div class="cd-top"><span class="cd-icon">${icon(danger ? 'error' : 'warning')}</span>
          <div class="cd-text">${title ? `<h2>${esc(title)}</h2>` : ''}${body ? `<p>${esc(body)}</p>` : ''}
            ${secret ? `<label class="cd-word cd-secret"><span>${esc(secret.label)}</span><input class="text-in" dir="ltr" maxlength="${secret.length}" autocomplete="off" autocapitalize="off" spellcheck="false" autofocus></label>` : ''}
            ${word ? `<label class="cd-word cd-type"><span>${esc(_('Type {word} to continue', {word}))}</span><input class="text-in" dir="ltr" autocomplete="off" spellcheck="false" ${secret ? '' : 'autofocus'}></label>` : ''}</div></div>
        <div class="cd-actions"><button class="btn btn-pill cd-cancel" value="no">${esc(_('Cancel'))}</button>
          <button class="btn ${danger ? 'btn-danger' : 'btn-primary'} btn-pill cd-ok" value="yes" ${word || secret ? 'disabled' : 'autofocus'}>${esc(ok)}<span class="btn-dot">${icon('play')}</span></button></div>
      </form>`;
    const typed = dlg.querySelector('.cd-type input'), hidden = dlg.querySelector('.cd-secret input');
    dlg.oninput = () => {
        dlg.querySelector('.cd-ok').disabled = Boolean(word && typed.value.trim().toUpperCase() !== word || secret && !hidden.value);
    };
    return new Promise(resolve => {
        dlg.addEventListener('close', () => {
            const value = secret ? hidden.value : true;
            if (hidden)
                hidden.value = '';
            resolve(dlg.returnValue === 'yes' ? value : false);
        }, {once: true});
        dlg.returnValue = '';
        dlg.showModal();
    });
}
