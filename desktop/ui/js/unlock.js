// Locked drives: the "Remove lock" page. The work is done in unlock.rs, started through
// the administrator prompt (start_write_test in app.rs).
import {_, fmt, esc, icon, kv, lvl, invoke, toast, displayName, deviceId} from './common.js';
import {confirmAsk, took} from './flash.js';
import {unlockScene, sceneCard} from './art.js';

const LOCKS = {
    psid: {label: () => _('Self-encrypting drive (Opal)'),
        desc: () => _('The drive encrypts its data and is locked. The PSID, a code of 32 characters printed on its label, resets it to its factory state. All data is lost.')},
    readonly: {label: () => _('Write protection'),
        desc: () => _('The drive can only be read. The app can remove a protection that the system has set. It cannot change a switch on the drive, or a worn-out flash drive that has locked itself.')},
    bitlocker: {label: () => _('BitLocker'),
        desc: () => _('A volume is encrypted and locked. If you have its password or recovery key, unlock it in Windows: the data stays. Without them, the only way to use the drive again is to delete everything and format it.')},
};
const CAN_KEEP = ['readonly'];
const FS = {ntfs: 'NTFS', exfat: 'exFAT', ext4: 'ext4'};
const chosen = new Map(); // disk key -> {lock, fs}
const starting = new Set();

function choice(d) {
    const c = chosen.get(d.key) ?? {}, {locks, fs} = d.lock;
    return {lock: locks.includes(c.lock) ? c.lock : locks[0], fs: fs.includes(c.fs) ? c.fs : fs[0]};
}

function errorText(e) {
    switch (e) {
    case 'power_cycle': return _('The drive accepts no more attempts now. Disconnect it from power completely, connect it again, then try once more.');
    case 'no_passthrough': return _('The USB case or adapter does not pass this command on. Connect the drive directly or with another adapter.');
    case 'bad_psid': return _('The PSID has 32 letters and digits. It is printed on the label of the drive.');
    case 'wrong_psid': return _('The drive refused the PSID. Compare it with the label: 0 and O, 1 and I are easily mixed up.');
    case 'no_psid': return _('This drive cannot be reset with a PSID.');
    case 'hardware': return _('The write protection comes from the drive itself. On an SD card check the lock switch. A flash drive that locks itself is at the end of its life.');
    case 'policy': return _('Windows is set to write to no USB drive (StorageDevicePolicies). This setting has to be changed first.');
    case 'reconnect': return _('Disconnect the drive, connect it again, then format it in the system.');
    case 'busy': return _('The drive is in use. Close the files and programs that use it (on Linux, unmount it), then try again.');
    case 'boot': return blockedText('boot');
    case 'unsupported': return blockedText('unsupported');
    case 'no_identify':
    case 'another_drive': return _('The drive could not be identified for certain. Disconnect it, connect it again, then try once more.');
    case 'no_answer': return _('The drive stopped answering. Check its cable or port.');
    default: return String(e).startsWith('refused') ? `${_('The drive refused the command.')} ${String(e).slice(8)}`.trim() : e;
    }
}

function blockedText(why) {
    return why === 'system' || why === 'boot' ? _('The computer starts from this drive, so its lock cannot be removed from here.')
        : _('The app cannot remove the lock of this drive.');
}

/** Text and level of a finished run (also of its short entry in the test history). */
export function unlockText(e) {
    if (e.error)
        return [errorText(e.error), 'warning'];
    if (e.format_error)
        return [`${_('The lock was removed, but the drive could not be formatted.')} ${errorText(e.format_error)}`, 'warning'];
    if (e.verdict === 'formatted')
        return [_('The lock was removed and the drive was formatted ({fs}). It is ready to use.', {fs: FS[e.fs] ?? e.fs}), 'good'];
    return [_('The lock was removed. The data is still there.'), 'good'];
}

const select = (d, what, label, options, value) => `<span class="sf-label">${esc(label)}</span>
    <div class="sf-field"><span class="select"><select data-unlock-set="${what}" data-key="${esc(d.key)}" aria-label="${esc(label)}">${options.map(([k, t]) =>
        `<option value="${esc(k)}" ${String(k) === String(value) ? 'selected' : ''}>${esc(t)}</option>`).join('')}</select></span></div>`;

const warn = text => `<div class="issue issue-${lvl('warning')}">${icon('warning')}<span>${esc(text)}</span></div>`;

function body(d) {
    const e = d.flash_tests?.unlock;
    if (e?.running) {
        const text = e.phase === 'format' ? _('Formatting…') : _('Removing the lock…');
        return `<div class="running"><b>${esc(text)}</b>
            <span class="muted">${esc(_('This cannot be stopped. Do not switch the computer off.'))}</span></div>`;
    }
    const done = e?.finished ? unlockText(e) : null;
    const last = done ? `<div class="issue issue-${lvl(done[1])}">${icon(done[1] === 'good' ? 'ok' : 'warning')}<span>${esc(done[0])}</span></div>
        <div class="kv-grid">${kv(_('Lock'), LOCKS[e.lock]?.label())}${kv(_('Last run'), fmt.ago(e.finished))}${kv(_('Duration'), took(e.finished - e.started))}</div>` : '';
    const {locks, blocked, fs} = d.lock;
    if (!locks.length)
        return last || `<p class="muted">${esc(_('No lock was found on this drive: no locked encryption, no write protection.'))}</p>`;
    if (blocked)
        return `${warn(blockedText(blocked))}${last}`;
    const c = choice(d);
    const busy = starting.has(d.key) || d.read_test?.running || Object.values(d.flash_tests ?? {}).some(t => t?.running);
    const off = busy ? 'disabled' : '';
    const wait = starting.has(d.key) ? _('Waiting…') : null;
    return `<div class="sf-form">
          ${locks.length > 1 ? select(d, 'lock', _('Lock'), locks.map(l => [l, LOCKS[l]?.label() ?? l]), c.lock) : `<span class="sf-label">${esc(_('Lock'))}</span><div class="sf-field"><b>${esc(LOCKS[c.lock]?.label() ?? c.lock)}</b></div>`}
          ${fs.length ? select(d, 'fs', _('File system after formatting'), fs.map(f => [f, FS[f] ?? f]), c.fs) : ''}</div>
        <p class="muted small">${esc(LOCKS[c.lock]?.desc() ?? '')}</p>
        ${c.lock === 'psid' ? `<p class="t-warn small">${esc(_('Experimental: not yet tried on a real locked drive.'))}</p>` : ''}
        <div class="btn-row">${CAN_KEEP.includes(c.lock) ? `<button type="button" class="btn btn-primary btn-pill" data-unlock="keep" data-key="${esc(d.key)}" ${off}>${esc(wait ?? _('Only remove the lock'))}<span class="btn-dot">${icon('play')}</span></button>` : ''}
          ${fs.length ? `<button type="button" class="btn btn-danger btn-pill" data-unlock="format" data-key="${esc(d.key)}" ${off}>${esc(wait ?? _('Remove the lock and format'))}<span class="btn-dot">${icon('play')}</span></button>` : ''}</div>${last}`;
}

/** Also after the work: without a lock left, its result is all there is to show. */
export const canUnlock = d => Boolean(d.lock && (d.lock.locks.length || d.flash_tests?.unlock));

export function unlockPanel(d) {
    if (!d.lock)
        return '';
    return sceneCard(unlockScene(d, !d.lock.locks.length), `<header class="chart-head"><h3>${esc(_('Remove a lock and format'))}</h3></header>${body(d)}`);
}

export function setUnlock(el) {
    const {unlockSet, key} = el.dataset;
    chosen.set(key, {...chosen.get(key), [unlockSet]: el.value});
}

/** `render`: draws the tab again. */
export async function startUnlock(settings, d, keep, render) {
    if (!d?.lock?.locks.length || d.lock.blocked || starting.has(d.key))
        return;
    const c = choice(d);
    const line = [`[${Number.isInteger(d.disk_number) ? d.disk_number : deviceId(d)}]`, d.capacity ? fmt.bytes(d.capacity) : null,
        d.drive_letters?.join(' ') || null, displayName(settings, d), d.serial ? `[${d.serial}]` : null].filter(Boolean).join('  ');
    const secret = c.lock === 'psid' ? {label: _('PSID from the label of the drive'), length: 48} : null;
    const answer = await confirmAsk(`${keep ? _('The lock of this drive is removed. The data stays:') : _('ALL DATA on these drives is deleted for good. This cannot be undone:')}\n\u2066${line}\u2069`,
        keep ? _('Remove the lock') : _('Delete everything'), !keep, {title: keep ? _('Remove the lock?') : _('Remove the lock and format?'), word: keep ? null : 'DELETE', secret});
    if (answer === false)
        return;
    starting.add(d.key);
    render();
    let err = null;
    try {
        const options = {lock: c.lock, keep, fs: c.fs ?? '', ...secret ? {secret: answer} : {}};
        await invoke('start_write_test', {req: {action: 'surface', mode: 'unlock', disks: [{key: d.key, size: d.lock.size ?? 0}], options}});
    } catch (e) {
        err = String(e) === 'not-running' ? _('Collector service is not running') : String(e) === 'cancelled' ? _('Not started: administrator approval was not given.') : String(e);
    }
    starting.delete(d.key);
    toast(err ?? _('Request sent'), err ? 'warn' : 'good');
    render();
}
