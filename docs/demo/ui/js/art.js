// Drawings: the buttons of the toolbar and the scene on each tool's page, with the disk itself
// in it (by its type). The scenes show the disk's own data where there is some. Colors: css/style.css.
import {_, fmt, esc, lvl} from './common.js';

const rect = (x, y, w, h, r, cls, extra = '') => `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="${r}" class="${cls}" ${extra}/>`;
const circle = (x, y, r, cls, extra = '') => `<circle cx="${x}" cy="${y}" r="${r}" class="${cls}" ${extra}/>`;
const path = (d, cls, extra = '') => `<path d="${d}" class="${cls}" ${extra}/>`;
/** endless motion keeps its place when the page is drawn again */
const clock = secs => `--t:-${((Date.now() / 1000) % secs).toFixed(2)}s`;

// ------------------------------------------------------------------ the disk, 72 x 56

const DISKS = {
    nvme: () => `${rect(3, 17, 66, 23, 4, 'a-body')}${rect(3, 17, 66, 5, 2.5, 'a-high')}
        ${[20, 23.5, 27, 32, 35.5].map(y => rect(3, y, 6, 2, 0.6, 'a-gold')).join('')}
        ${rect(14, 23, 13, 12, 2, 'a-chip')}${rect(30, 23, 13, 12, 2, 'a-chip')}${rect(46, 23, 10, 12, 2, 'a-chip')}
        ${rect(16.5, 27.5, 8, 3, 1, 'a-volt')}${circle(66, 28.5, 3.4, 'a-hole')}`,
    ssd: () => `${rect(12, 6, 48, 44, 7, 'a-body')}${rect(12, 6, 48, 9, 4.5, 'a-high')}
        ${[[17, 11], [55, 11], [17, 45], [55, 45]].map(([x, y]) => circle(x, y, 1.6, 'a-hole')).join('')}
        ${rect(19, 19, 34, 20, 3, 'a-chip')}${rect(23, 23.5, 15, 3.4, 1.2, 'a-volt')}${rect(23, 30, 24, 2.4, 1.2, 'a-metal2')}`,
    hdd: () => `${rect(13, 3, 46, 50, 7, 'a-body')}${rect(13, 3, 46, 8, 4, 'a-high')}
        ${circle(35, 25, 17, 'a-metal')}${circle(35, 25, 13, 'a-track')}${circle(35, 25, 9, 'a-track')}${circle(35, 25, 4.6, 'a-volt')}${circle(35, 25, 1.6, 'a-hole')}
        ${path('M53 46 L41 31', 'a-arm')}${circle(53, 46, 3.6, 'a-high')}`,
    flash: () => `${rect(3, 19, 17, 18, 2, 'a-metal')}${rect(7, 23, 4, 3.4, 0.8, 'a-hole')}${rect(7, 29.6, 4, 3.4, 0.8, 'a-hole')}
        ${rect(18, 13, 50, 30, 9, 'a-body')}${rect(18, 13, 50, 7, 3.5, 'a-high')}${rect(26, 26, 18, 4, 1.6, 'a-volt')}${circle(60, 28, 3.6, 'a-hole')}`,
    card: () => `${path('M18 5 h26 l12 12 v30 a5 5 0 0 1 -5 5 h-33 a5 5 0 0 1 -5 -5 v-37 a5 5 0 0 1 5 -5 z', 'a-body')}
        ${[20, 26, 32, 38].map(x => rect(x, 9, 3.4, 9, 1, 'a-gold')).join('')}${rect(20, 27, 29, 16, 3, 'a-chip')}${rect(24, 32, 14, 3.6, 1.2, 'a-volt')}`,
    virtual: () => `${rect(20, 5, 40, 32, 7, 'a-ghost')}${rect(12, 17, 44, 34, 7, 'a-body')}${rect(12, 17, 44, 8, 4, 'a-high')}
        ${rect(19, 31, 16, 3.6, 1.4, 'a-volt')}${rect(19, 38, 28, 2.6, 1.2, 'a-metal2')}`,
    raid: () => [4, 21, 38].map(y => `${rect(9, y, 54, 14, 4.5, 'a-body')}${rect(15, y + 5.4, 20, 3.2, 1.2, 'a-metal2')}${circle(55, y + 7, 2.4, 'a-volt')}`).join(''),
};

function shape(d) {
    if (d.raid)
        return 'raid';
    if (d.kind === 'flash')
        return d.is_card ? 'card' : 'flash';
    if (d.kind === 'nvme' || d.kind === 'virtual')
        return d.kind;
    return d.media === 'hdd' || (d.kind === 'hdd' && d.media !== 'ssd') || (d.kind === 'sas' && d.media !== 'ssd') ? 'hdd' : 'ssd';
}

// ------------------------------------------------------------------ toolbar, 56 x 44

const slab = `${rect(5, 5, 46, 34, 7, 'a-body')}${rect(5, 5, 46, 7, 3.5, 'a-high')}`;
const PULSE = 'M9 25 H18 L22 16 L28 34 L33 20 L36 25 H47';
const lockShape = (x, y, open) => `${path(`M${x + 6} ${y + 14} v-6 a7 7 0 0 1 14 0 ${open ? 'v1.5' : 'v6'}`, 'a-shackle')}${rect(x, y + 13, 26, 19, 5, 'a-volt')}${circle(x + 13, y + 21, 2.6, 'a-ink')}${rect(x + 11.8, y + 22, 2.4, 5, 1, 'a-ink')}`;
const TOOLS = {
    tests: () => `${slab}${path(PULSE, 'a-pulse')}`,
    surface: () => `${slab}${Array.from({length: 18}, (_x, i) => rect(10 + i % 6 * 6.2, 15 + Math.floor(i / 6) * 6.8, 5, 5.4, 1.3, `a-volt o${[4, 3, 4, 2, 3, 1, 4, 4, 2, 3, 4, 1, 3, 4, 4, 2, 1, 1][i]}`)).join('')}`,
    bench: () => `${path('M9 35 A19 19 0 0 1 47 35', 'a-arc')}${path('M9 35 A19 19 0 0 1 38.7 19.4', 'a-arc on')}${path('M28 35 L37.5 22', 'a-needle')}${circle(28, 35, 4, 'a-metal')}`,
    erase: () => `${path('M12 5 H27 V39 H12 A7 7 0 0 1 5 32 V12 A7 7 0 0 1 12 5 Z', 'a-body')}${path('M12 5 H27 V12 H5 A7 7 0 0 1 12 5 Z', 'a-high')}
        ${[[29, 6, 7, 4], [29, 15, 7, 4], [29, 24, 7, 4], [29, 32, 7, 4], [38, 10, 5.5, 3], [38, 20, 5.5, 3], [38, 29, 5.5, 3], [45.5, 6, 4, 2], [45.5, 16, 4, 2], [45.5, 25, 4, 2], [45.5, 34, 4, 1]].map(([x, y, s, o]) => rect(x, y, s, s, 1.4, `a-crit o${o}`)).join('')}`,
    unlock: () => lockShape(15, 5, true),
};
export const toolArt = name => `<svg class="art" viewBox="0 0 56 44" aria-hidden="true">${TOOLS[name]()}</svg>`;

// ------------------------------------------------------------------ scenes, 240 x 150

const scene = (cls, body, style = '') => `<div class="scene ${cls}" aria-hidden="true"><svg viewBox="0 0 240 150" ${style ? `style="${style}"` : ''}>${body}</svg></div>`;
const bigDisk = (d, x, y, k) => `<g transform="translate(${x} ${y}) scale(${k})">${DISKS[shape(d)]()}</g>`;
const label = (x, y, text, cls) => `<text x="${x}" y="${y}" class="${cls}" text-anchor="middle">${esc(text)}</text>`;

/** The health score in a ring, on a running heartbeat. */
export function healthScene(d) {
    const score = typeof d.health?.score === 'number' ? d.health.score : null, c = 2 * Math.PI * 46;
    const beat = 'h14 l6 -20 l9 42 l8 -30 l5 8 h18';
    return scene(`lvl-${lvl(d.health?.level)}`, `${path(`M-120 75 ${`${beat} `.repeat(7)}`, 'sc-beat')}${circle(120, 75, 60, 'sc-back')}${circle(120, 75, 46, 'sc-ring')}
        ${score === null ? '' : circle(120, 75, 46, 'sc-ring on', `stroke-dasharray="${(c * score / 100).toFixed(1)} 999" transform="rotate(-90 120 75)"`)}
        ${label(120, 84, score === null ? '—' : fmt.num(score), 'sc-num')}${label(120, 101, _('Health'), 'sc-cap')}`, clock(3));
}

/** The surface as blocks: the last read test where there is one, else a scan passing over it. */
export function surfaceScene(d) {
    const map = d.read_test?.map ?? [], COLS = 16, ROWS = 8;
    const speeds = map.filter(v => typeof v === 'number' && v > 0).sort((a, b) => a - b), med = speeds[speeds.length >> 1] || 1;
    const cells = Array.from({length: COLS * ROWS}, (_x, i) => {
        const v = map.length ? map[Math.floor(i * 100 / (COLS * ROWS))] : null;
        const cls = v === -1 ? 'a-crit' : v === -2 ? 'a-warn' : typeof v === 'number' ? `a-volt o${v < med * 0.45 ? 1 : v < med * 0.65 ? 2 : v < med * 0.85 ? 3 : 4}` : 'sc-cell';
        return rect(8 + i % COLS * 14, 11 + Math.floor(i / COLS) * 16.2, 11.6, 13.6, 3, cls);
    }).join('');
    return scene('', `${cells}${!map.length || d.read_test?.running ? rect(0, 4, 30, 142, 8, 'sc-scan') : ''}`, clock(4));
}

/** Share (0..1) of a speed on the dials and bars: logarithmic, so slow drives show too. */
export const speedShare = (mbps, top) => (typeof mbps === 'number' && mbps > 0 ? Math.min(1, Math.log10(1 + mbps) / Math.log10(1 + top)) : 0);
/** Length of a filled arc; the live dial (bench.js) sets the same attribute. */
export const DIAL = {read: 92, write: 74};
export const dialDash = (kind, share) => `${(Math.PI * DIAL[kind] * share).toFixed(1)} 999`;

/** Read and write speed on one dial: the last result, or `live` {read, write} while a test
 *  runs. `speed` writes a number in the page's own way. */
export function benchScene(d, top, speed, live = null) {
    const r = d.flash_tests?.bench?.results?.seq_q8, v = live ?? {read: r?.read?.mbps, write: r?.write?.mbps};
    const dial = kind => {
        const rad = DIAL[kind], arc = `M${120 - rad} 118 A${rad} ${rad} 0 0 1 ${120 + rad} 118`, share = speedShare(v[kind], top);
        return `${path(arc, 'sc-dial')}${live || share ? path(arc, `sc-dial ${kind} ${share < 0.01 ? 'zero' : ''}`, `data-dial="${kind}" stroke-dasharray="${dialDash(kind, share)}"`) : ''}`;
    };
    const main = live ? Math.max(live.read, live.write) : v.read;
    const ticks = Array.from({length: 11}, (_x, i) => {
        const t = Math.PI * i / 10, at = rad => `${(120 - rad * Math.cos(t)).toFixed(1)} ${(118 - rad * Math.sin(t)).toFixed(1)}`;
        return path(`M${at(60)} L${at(54)}`, 'sc-tick');
    }).join('');
    return scene(live ? 'on-air' : '', `${dial('read')}${dial('write')}${ticks}
        ${typeof main === 'number' ? `<text x="120" y="104" class="sc-num" text-anchor="middle" data-dial-num>${esc(speed(main))}</text>${label(120, 122, _('MB/s'), 'sc-cap')}`
            : `${path('M120 118 L91.4 82', 'a-needle')}${circle(120, 118, 8, 'a-metal')}`}`);
}

/** The disk falling into blocks; behind a shield when it must not be erased. */
export function eraseScene(d, blocked) {
    if (blocked) {
        return scene('calm', `${bigDisk(d, 48, 19, 2)}${path('M172 60 l30 11 v22 c0 21 -13 35 -30 42 c-17 -7 -30 -21 -30 -42 v-22 z', 'sc-shield')}${path('M159 97 l9 9 l18 -19', 'sc-check')}`);
    }
    const bits = Array.from({length: 30}, (_x, i) => {
        const col = i % 6, row = Math.floor(i / 6), s = 13 - col * 1.7;
        return rect(142 + col * 16 + (row % 2) * 4, 26 + row * 21, s, s, 3, 'a-crit sc-bit', `style="--b:${(col * 0.28 + (row * 7 % 5) * 0.12).toFixed(2)}s;--o:${(1 - col * 0.15).toFixed(2)}"`);
    }).join('');
    return scene('', `${bigDisk(d, 2, 19, 2)}${bits}`, clock(3.2));
}

export function unlockScene(d, open) {
    return scene('', `${bigDisk(d, 20, 19, 2)}<g transform="translate(138 52) scale(2.2)">${lockShape(0, 0, open)}</g>`);
}

/** A card with its scene beside the text. */
export const sceneCard = (art, html, cls = '') => `<section class="card scene-card ${cls}"><div class="scene-body">${html}</div>${art}</section>`;
