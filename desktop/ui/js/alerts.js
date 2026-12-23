// Alerts: looks at every new snapshot of the disks and, when something happens, shows a desktop
// notification, plays a sound and / or sends an e-mail, as chosen in Settings › Alerts. Runs in
// the main window, which stays loaded (hidden) while the app is in the tray.
//
// A condition (too hot, health low, almost full…) alerts once when it starts and again only
// after "alert-repeat" hours while it lasts; one-off events (new errors, a test finished, a
// disk connected) alert each time. What already alerted is remembered across restarts.
import {fixText} from './surface.js';
import {eraseText} from './erase.js';
import {unlockText} from './unlock.js';
import {_, fmt, invoke, displayName, esc} from './common.js';
import {getLanguageTag} from '../lib/i18n.js';

/** [event, default actions] in the order of the settings table */
export const EVENTS = [
    ['failure', {notify: true, sound: true, email: true}],
    ['health-warn', {notify: true}],
    ['health-crit', {notify: true, sound: true, email: true}],
    ['temp-warn', {notify: true}],
    ['temp-crit', {notify: true, sound: true, email: true}],
    ['errors', {notify: true, email: true}],
    ['space', {notify: true}],
    ['test', {notify: true}],
    ['added', {}],
    ['removed', {notify: true}],
];
export const ACTIONS = ['notify', 'sound', 'email'];
const DEFAULTS = Object.fromEntries(EVENTS);
const STORE = 'dg-alerts';
const HYSTERESIS = 3;
/** issue codes that mean the disk itself expects to fail */
const FAILURE_CODES = new Set(['smart_failed', 'attr_failing_now', 'nvme_critical_warning', 'spare_low']);
/** error counters that only ever grow on a healthy disk: [counter, label] */
const ERROR_COUNTERS = [
    ['reallocated', 'Reallocated sectors'], ['pending', 'Pending sectors'], ['offline_uncorrectable', 'Uncorrectable sectors'],
    ['reported_uncorrect', 'Reported uncorrectable errors'], ['crc_errors', 'CRC errors (cable)'], ['media_errors', 'Media errors'],
    ['grown_defects', 'Grown defects'], ['scsi_uncorrected', 'Uncorrected read/write errors'],
];

export function alertOn(settings, event, action) {
    const o = settings.o.alerts?.[event];
    return o && action in o ? Boolean(o[action]) : Boolean(DEFAULTS[event]?.[action]);
}

export function emailReady(settings) {
    const s = settings.o;
    return Boolean(s['email-enabled'] && String(s['email-server'] ?? '').trim() && String(s['email-to'] ?? '').trim());
}

let settings = null;
let st = load();
let mailQueue = [];
let mailTimer = 0;
let gone = new Map();      // disk key -> snapshots it has been missing

function load() {
    try {
        const v = JSON.parse(localStorage.getItem(STORE));
        if (v && typeof v === 'object')
            return {active: {}, base: {}, temp: {}, tests: {}, known: null, daily: '', ...v};
    } catch {}
    return {active: {}, base: {}, temp: {}, tests: {}, known: null, daily: ''};
}

function save() {
    try {
        localStorage.setItem(STORE, JSON.stringify(st));
    } catch {}
}

// ------------------------------------------------------------------ actions

function fire(event, level, title, body, disk = null) {
    if (alertOn(settings, event, 'notify'))
        invoke('alert_notify', {title, body}).catch(() => {});
    if (alertOn(settings, event, 'sound'))
        invoke('alert_sound', {level}).catch(() => {});
    if (alertOn(settings, event, 'email') && emailReady(settings)) {
        mailQueue.push({level, title, body, disk});
        // several alerts of one snapshot go out as one e-mail
        clearTimeout(mailTimer);
        mailTimer = setTimeout(flushMail, 4000);
    }
}

async function flushMail() {
    const items = mailQueue;
    mailQueue = [];
    if (!items.length)
        return;
    const subject = items.length === 1 ? `Disk Guardian: ${items[0].title}` : `Disk Guardian: ${_('{n} alerts', {n: fmt.num(items.length)})}`;
    const text = items.map(i => `• ${i.title}\n  ${i.body}`).join('\n\n');
    const rows = items.map(i => `<tr><td style="padding:10px 12px;border-bottom:1px solid #e6e6e6">
        <b style="color:${i.level === 'critical' ? '#c0392b' : '#b7791f'}">${esc(i.title)}</b><br><span style="color:#444">${esc(i.body)}</span></td></tr>`).join('');
    try {
        await sendMail(subject, `${text}\n\n${footerText()}`, mailHtml(_('Alerts'), `<table style="width:100%;border-collapse:collapse">${rows}</table>`));
    } catch (e) {
        console.warn('alert e-mail failed', e);
    }
}

let platform = {};
let disksNow = () => [];

function footerText() {
    return `${platform.hostname ? `${_('Computer')}: ${platform.hostname} · ` : ''}${new Date().toLocaleString(getLanguageTag())}\n— Disk Guardian`;
}

/** A small HTML e-mail: title, `inner` and the state of every disk. */
function mailHtml(title, inner, withDisks = true) {
    const dir = document.documentElement.dir || 'ltr';
    const list = withDisks ? disksNow() : [];
    const unit = settings.get_string('temp-unit') || 'C';
    const color = {critical: '#c0392b', warning: '#b7791f', good: '#2f855a'};
    const table = list.length ? `<h3 style="margin:22px 0 8px;font-size:15px">${esc(_('Disks'))}</h3>
      <table style="width:100%;border-collapse:collapse;font-size:13px">${list.map(d => `<tr>
        <td style="padding:7px 10px;border-bottom:1px solid #eee"><b>${esc(displayName(settings, d))}</b><br><span style="color:#777">${esc([fmt.kindLabel(d), d.capacity ? fmt.bytes(d.capacity) : null, d.serial].filter(Boolean).join(' · '))}</span></td>
        <td style="padding:7px 10px;border-bottom:1px solid #eee;color:${color[d.health?.level] ?? '#555'}">${esc(fmt.levelLabel(d.health?.level))}${typeof d.health?.score === 'number' ? ` · ${esc(fmt.num(d.health.score))}%` : ''}</td>
        <td style="padding:7px 10px;border-bottom:1px solid #eee">${esc(typeof d.temperature?.current === 'number' ? fmt.temp(d.temperature.current, unit) : '—')}</td></tr>`).join('')}</table>` : '';
    return `<!DOCTYPE html><html dir="${dir}"><body style="margin:0;padding:24px;background:#f4f4f1;font-family:Segoe UI,Tahoma,Arial,sans-serif;color:#111">
      <div style="max-width:620px;margin:auto;background:#fff;border-radius:14px;overflow:hidden">
        <div style="background:#0E0E10;color:#D4F25A;padding:16px 22px;font-size:17px;font-weight:700">Disk Guardian · ${esc(title)}</div>
        <div style="padding:18px 22px">${inner}${table}
          <p style="margin:22px 0 0;color:#888;font-size:12px">${esc(footerText()).replace(/\n/g, '<br>')}</p></div></div></body></html>`;
}

export function sendMail(subject, text, html, password = null) {
    return invoke('send_email', {subject, text, html, password});
}

/** "Send test e-mail" in the settings. */
export function sendTestMail(password) {
    return sendMail(`Disk Guardian: ${_('Test e-mail')}`, `${_('E-mail alerts are working.')}\n\n${footerText()}`,
        mailHtml(_('Test e-mail'), `<p>${esc(_('E-mail alerts are working.'))}</p>`), password);
}

/** The daily status e-mail: every disk's health, temperature and problems. */
async function sendDaily() {
    const list = disksNow();
    const unit = settings.get_string('temp-unit') || 'C';
    const lines = list.map(d => `${displayName(settings, d)}: ${fmt.levelLabel(d.health?.level)}${typeof d.health?.score === 'number' ? ` (${d.health.score}%)` : ''}`
        + `, ${typeof d.temperature?.current === 'number' ? fmt.temp(d.temperature.current, unit) : '—'}`
        + (d.health?.issues ?? []).filter(i => i.severity !== 'info').map(i => `\n  - ${fmt.issueText(i, unit)}`).join(''));
    const issues = list.flatMap(d => (d.health?.issues ?? []).filter(i => i.severity !== 'info')
        .map(i => `<li><b>${esc(displayName(settings, d))}</b>: ${esc(fmt.issueText(i, unit))}</li>`));
    await sendMail(`Disk Guardian: ${_('Daily status')}`, `${lines.join('\n')}\n\n${footerText()}`,
        mailHtml(_('Daily status'), issues.length ? `<ul style="padding-inline-start:18px">${issues.join('')}</ul>` : `<p>${esc(_('No problems found'))}</p>`));
}

function checkDaily() {
    if (!settings || !settings.o['email-daily'] || !emailReady(settings) || !disksNow().length)
        return;
    const now = new Date();
    const today = `${now.getFullYear()}-${now.getMonth() + 1}-${now.getDate()}`;
    const [h, m] = String(settings.o['email-daily-time'] || '12:00').split(':').map(Number);
    if (st.daily === today || now.getHours() * 60 + now.getMinutes() < (h || 0) * 60 + (m || 0))
        return;
    st.daily = today;
    save();
    sendDaily().catch(e => console.warn('daily e-mail failed', e));
}

// ------------------------------------------------------------------ conditions

/** Every condition that is true now: [{id, event, level, title, body}] */
function conditions(list) {
    const out = [];
    const unit = settings.get_string('temp-unit') || 'C';
    const hw = settings.get_int('alert-health-warn') || 50, hc = settings.get_int('alert-health-crit') || 25;
    const space = settings.get_int('alert-space') || 10;
    for (const d of list) {
        const name = displayName(settings, d);
        const issues = d.health?.issues ?? [];
        const fail = issues.find(i => FAILURE_CODES.has(i.code));
        if (fail || d.smart?.passed === false)
            out.push({id: `failure:${d.key}`, event: 'failure', level: 'critical', title: _('{disk}: failure expected', {disk: name}),
                body: `${fail ? `${fmt.issueText(fail, unit)}. ` : ''}${_('Back up your data now.')}`});
        const score = d.health?.score;
        if (typeof score === 'number' && score < hw) {
            const crit = score < hc;
            const top = issues.find(i => i.severity !== 'info');
            out.push({id: `health-${crit ? 'crit' : 'warn'}:${d.key}`, event: crit ? 'health-crit' : 'health-warn', level: crit ? 'critical' : 'warning',
                title: _('{disk}: health is {score}%', {disk: name, score: fmt.num(score)}), body: top ? fmt.issueText(top, unit) : ''});
        }
        // temperature, with a few degrees of hysteresis so it does not flap at the limit
        const t = d.temperature?.current;
        if (typeof t === 'number') {
            const [w, c] = fmt.tempThresholds(settings, d);
            const prev = st.temp[d.key] ?? 'ok';
            let lvl = t >= c ? 'crit' : t >= w ? 'warn' : 'ok';
            if (lvl === 'ok' && prev !== 'ok' && t > w - HYSTERESIS)
                lvl = 'warn';
            if (lvl === 'warn' && prev === 'crit' && t > c - HYSTERESIS)
                lvl = 'crit';
            st.temp[d.key] = lvl;
            if (lvl !== 'ok')
                out.push({id: `temp-${lvl}:${d.key}`, event: `temp-${lvl}`, level: lvl === 'crit' ? 'critical' : 'warning',
                    title: _(lvl === 'crit' ? '{disk} is very hot: {temp}' : '{disk} is hot: {temp}', {disk: name, temp: fmt.temp(t, unit)}),
                    body: `${_('Limit')}: ${fmt.temp(lvl === 'crit' ? c : w, unit)} · ${_('Consider improving airflow or reducing load.')}`});
        }
        // free space of every volume / file system
        const vols = (d.volumes ?? []).filter(v => v.size).map(v => [v.letter || v.label, v.size, v.free ?? 0]);
        for (const seg of fmt.partitionSegments(d)) {
            const u = fmt.partitionUsage(seg);
            if (u && seg.kind !== 'free')
                vols.push([fmt.partitionTitle(seg), u.size, u.size - u.used]);
        }
        for (const [label, size, free] of vols) {
            if (size > 1e9 && free / size * 100 < space)
                out.push({id: `space:${d.key}:${label}`, event: 'space', level: 'warning', title: _('{drive} is almost full', {drive: label}),
                    body: _('{free} free of {size}', {free: fmt.bytes(free), size: fmt.bytes(size)})});
        }
    }
    return out;
}

/** One-off events since the last snapshot. */
function events(list) {
    const out = [];
    const keys = new Set(list.map(d => d.key));
    for (const d of list) {
        const name = displayName(settings, d);
        // error counters that grew
        const c = d.counters ?? {};
        const base = st.base[d.key] ?? {};
        const grew = ERROR_COUNTERS.filter(([k]) => typeof c[k] === 'number' && typeof base[k] === 'number' && c[k] > base[k]);
        if (grew.length)
            out.push({event: 'errors', level: 'warning', title: _('{disk}: new disk errors', {disk: name}),
                body: grew.map(([k, label]) => `${_(label)}: ${fmt.num(base[k])} → ${fmt.num(c[k])}`).join(' · ')});
        st.base[d.key] = {...base, ...Object.fromEntries(ERROR_COUNTERS.filter(([k]) => typeof c[k] === 'number').map(([k]) => [k, c[k]]))};
        // a self-test or read test that was running and is not any more
        const was = st.tests[d.key] ?? {};
        const now = {self: Boolean(d.self_test?.running), read: Boolean(d.read_test?.running), fix: Boolean(d.flash_tests?.quickfix?.running), erase: Boolean(d.flash_tests?.erase?.running), unlock: Boolean(d.flash_tests?.unlock?.running)};
        if (was.self && !now.self) {
            const last = d.self_tests?.[0];
            out.push({event: 'test', level: last?.passed === false ? 'critical' : 'warning', title: _('{disk}: self-test finished', {disk: name}),
                body: last?.status ?? ''});
        }
        if (was.read && !now.read && d.read_test) {
            const rt = d.read_test;
            out.push({event: 'test', level: rt.errors > 0 ? 'critical' : 'warning', title: _((rt.mode ?? 'read') === 'read' ? '{disk}: read test finished' : '{disk}: surface test finished', {disk: name}),
                body: rt.errors > 0 ? _('{n} unreadable areas', {n: fmt.num(rt.errors)}) : rt.aborted ? _('Stopped at {p}%', {p: fmt.num(rt.progress ?? 0, 1)}) : _('No errors')});
        }
        const fix = d.flash_tests?.quickfix;
        if (was.fix && !now.fix && fix) {
            const [text, level] = fix.error || fix.aborted ? [fix.error ?? _('Stopped'), 'warning'] : fixText(fix);
            out.push({event: 'test', level: level === 'critical' ? 'critical' : 'warning', title: _('{disk}: Quick Fix finished', {disk: name}), body: text});
        }
        const er = d.flash_tests?.erase;
        if (was.erase && !now.erase && er) {
            const [text, level] = eraseText(er);
            out.push({event: 'test', level: level === 'critical' ? 'critical' : 'warning', title: _('{disk}: secure erase finished', {disk: name}), body: text});
        }
        const un = d.flash_tests?.unlock;
        if (was.unlock && !now.unlock && un)
            out.push({event: 'test', level: 'warning', title: _('{disk}: removing the lock finished', {disk: name}), body: unlockText(un)[0]});
        st.tests[d.key] = now;
    }
    // disks that came or went (a disk must be missing from two snapshots in a row). Until
    // its first SMART read is done (the collector just started, e.g. after an update) a
    // disk is listed by its device path, not by its serial number: it would look like one
    // disk gone and another one added. Such disks are left out, and nothing counts as
    // gone while any of them is there.
    const settled = list.filter(d => !d.smart?.pending && !(d.smart?.standby && d.key === d.path));
    const pending = settled.length !== list.length;
    if (st.known) {
        for (const d of settled) {
            if (!st.known.includes(d.key))
                out.push({event: 'added', level: 'warning', title: _('{disk} was connected', {disk: displayName(settings, d)}),
                    body: [fmt.kindLabel(d), d.capacity ? fmt.bytes(d.capacity) : null].filter(Boolean).join(' · ')});
        }
        for (const k of st.known) {
            if (keys.has(k)) {
                gone.delete(k);
                continue;
            }
            if (pending)
                continue;
            gone.set(k, (gone.get(k) ?? 0) + 1);
            if (gone.get(k) === 2)
                out.push({event: 'removed', level: 'warning', title: _('{disk} was disconnected', {disk: st.names?.[k] ?? k}), body: ''});
        }
    }
    const stillGone = st.known ? st.known.filter(k => !keys.has(k) && (pending || (gone.get(k) ?? 0) < 2)) : [];
    st.known = [...new Set([...settled.map(d => d.key), ...stillGone])];
    st.names = Object.fromEntries([...Object.entries(st.names ?? {}).filter(([k]) => st.known.includes(k)),
        ...settled.map(d => [d.key, displayName(settings, d)])]);
    return out;
}

/** Called with every new snapshot of the disks. */
export function checkAlerts(snap) {
    if (!settings || snap.status !== 'ok' || !snap.state)
        return;
    const list = snap.state.disks ?? [];
    const now = Date.now();
    const repeat = (settings.get_int('alert-repeat') || 0) * 3600e3;
    const active = conditions(list);
    for (const c of active) {
        const at = st.active[c.id];
        if (!at || (repeat && now - at >= repeat)) {
            st.active[c.id] = now;
            // a critical alert replaces the warning of the same thing
            if (!(c.event.endsWith('-warn') && active.some(x => x.id === c.id.replace('-warn:', '-crit:'))))
                fire(c.event, c.level, c.title, c.body);
        }
    }
    const ids = new Set(active.map(c => c.id));
    for (const id of Object.keys(st.active))
        if (!ids.has(id))
            delete st.active[id];
    for (const e of events(list))
        fire(e.event, e.level, e.title, e.body);
    save();
    checkDaily();
}

/** Test buttons of the settings. */
export function testAlert(kind) {
    if (kind === 'sound')
        return invoke('alert_sound', {level: 'critical'});
    return invoke('alert_notify', {title: _('Test notification'), body: _('Alerts of Disk Guardian will look like this.')});
}

export function initAlerts(opts) {
    settings = opts.settings;
    platform = opts.platform ?? {};
    disksNow = opts.disks;
    setInterval(checkDaily, 60e3);
}

export function setAlertSettings(s) {
    settings = s;
}
