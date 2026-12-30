/* Hero picture: a hard disk platter under test. Every cell is a stretch of sectors; it lights up when
 * the arm reads it and fades until the next turn. The red ones could not be read. */
(() => {
'use strict';
const cv = document.getElementById('platter');
if (!cv)
    return;
const ctx = cv.getContext('2d');
const still = matchMedia('(prefers-reduced-motion: reduce)');
const TAU = Math.PI * 2, HEAD = -1.72, LEVELS = 9;
/** What motion.js moves: turning speed (and a boost while scrolling), how much of the platter is built,
 *  the arm (0 parked, 1 reading), the light behind it, size and offset. */
const P = window.DGPlatter = {speed: 1, boost: 0, build: 1, arm: 1, glow: 1, scale: 1, x: 0, y: 0, busy: false};
let W = 0, H = 0, R = 0, cx = 0, cy = 0, rings = [], colors = [], raf = 0, visible = true, last = 0, angle = 0.6;

function noise(i, j) {
    const s = Math.sin(i * 127.1 + j * 311.7) * 43758.5453;
    return s - Math.floor(s);
}

function palette() {
    const light = document.documentElement.dataset.theme === 'light';
    const mix = (a, b, t) => a.map((v, i) => Math.round(v + (b[i] - v) * t));
    const rest = light ? [214, 216, 220] : [30, 31, 35], lit = [212, 242, 90];
    colors = Array.from({length: LEVELS}, (_, i) => `rgb(${mix(rest, lit, (i / (LEVELS - 1)) ** 1.15)})`);
    colors.bad = '#FF4D5E';
    colors.metal = light ? '#FFFFFF' : '#17171A';
    colors.edge = light ? 'rgba(14,14,16,.16)' : 'rgba(255,255,255,.13)';
    colors.arm = light ? '#0E0E10' : '#ECEDEF';
}

function layout() {
    const box = cv.getBoundingClientRect(), dpr = Math.min(devicePixelRatio || 1, 2);
    W = box.width;
    H = box.height;
    cv.width = Math.round(W * dpr);
    cv.height = Math.round(H * dpr);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    const small = W < 860;
    R = small ? Math.min(W * 0.74, 330) : Math.min(W * 0.44, H * 0.8, 720);
    cx = small ? W * 0.66 : W * 0.5 + Math.min(W * 0.35, 590);
    cy = small ? H * 0.46 : H * 0.5;
    rings = [];
    const pitch = Math.max(11, R / 30);
    for (let r = R, i = 0; r > R * 0.36; r -= pitch, i++) {
        const n = Math.round(TAU * r / (pitch * 1.75)), cells = [];
        for (let j = 0; j < n; j++) {
            const weak = noise(i, j);
            cells.push(weak > 0.9935 ? -1 : 0.55 + 0.45 * noise(i + 40, j));
        }
        rings.push({r, n, w: pitch * 0.68, cells});
    }
}

function draw() {
    ctx.clearRect(0, 0, W, H);
    ctx.save();
    ctx.translate(cx + P.x, cy + P.y);
    ctx.rotate(-0.24);
    ctx.scale(P.scale, 0.62 * P.scale);

    ctx.fillStyle = colors.metal;
    ctx.strokeStyle = colors.edge;
    ctx.lineWidth = 1.5;
    ctx.beginPath();
    ctx.arc(0, 0, R * 0.3 + (R * 0.7 + 16) * P.build, 0, TAU);
    ctx.fill();
    ctx.stroke();

    // one path per ring and shade: a few hundred strokes instead of thousands
    for (let i = 0; i < rings.length; i++) {
        // the rings appear from the spindle outwards
        const {r, n, w, cells} = rings[i], shown = Math.min(1, Math.max(0, P.build * 1.5 * rings.length - (rings.length - 1 - i)) / (rings.length * 0.5));
        if (!shown)
            continue;
        ctx.globalAlpha = shown;
        const step = TAU / n, paths = new Map();
        for (let j = 0; j < n; j++) {
            const a = j * step + angle;
            const since = (((a - HEAD) % TAU) + TAU) % TAU;
            const v = cells[j];
            const key = v < 0 ? 'bad' : Math.round(Math.exp(-since * 0.62) * v * P.glow * (LEVELS - 1));
            let p = paths.get(key);
            if (!p)
                paths.set(key, p = new Path2D());
            p.moveTo(Math.cos(a) * r, Math.sin(a) * r);
            p.arc(0, 0, r, a, a + step * 0.8);
        }
        ctx.lineWidth = w;
        for (const [key, p] of paths) {
            ctx.strokeStyle = colors[key];
            ctx.stroke(p);
        }
    }

    ctx.globalAlpha = 1;

    // spindle
    ctx.fillStyle = colors.metal;
    ctx.strokeStyle = colors.edge;
    ctx.lineWidth = 1.5;
    for (const k of [0.3, 0.2, 0.07]) {
        ctx.beginPath();
        ctx.arc(0, 0, R * k, 0, TAU);
        ctx.fill();
        ctx.stroke();
    }
    ctx.fillStyle = colors.edge;
    for (let i = 0; i < 6; i++) {
        ctx.beginPath();
        ctx.arc(Math.cos(angle + i * TAU / 6) * R * 0.25, Math.sin(angle + i * TAU / 6) * R * 0.25, R * 0.014, 0, TAU);
        ctx.fill();
    }

    // the arm, from outside the platter to the innermost ring
    ctx.rotate(HEAD + (1 - P.arm) * 0.95);
    ctx.fillStyle = colors.arm;
    ctx.beginPath();
    ctx.moveTo(R * 0.37, -1.5);
    ctx.lineTo(R * 1.1, -R * 0.022);
    ctx.lineTo(R * 1.1, R * 0.022);
    ctx.lineTo(R * 0.37, 1.5);
    ctx.fill();
    ctx.beginPath();
    ctx.arc(R * 1.1, 0, R * 0.05, 0, TAU);
    ctx.fill();
    ctx.restore();
}

function frame(t) {
    raf = 0;
    // 30 pictures a second are enough for a slow turn
    if (t - last > (P.busy || P.boost > 0.2 ? 12 : 31)) {
        angle = (angle + Math.min(t - last, 100) * 0.00034 * (P.speed + P.boost)) % TAU;
        last = t;
        draw();
    }
    run();
}

function run() {
    if (!raf && visible && !still.matches && !document.hidden)
        raf = requestAnimationFrame(frame);
}

function reset() {
    palette();
    layout();
    draw();
    run();
}

new IntersectionObserver(([e]) => { visible = e.isIntersecting; run(); }).observe(cv);
document.addEventListener('visibilitychange', run);
still.addEventListener('change', run);
new ResizeObserver(reset).observe(cv);
new MutationObserver(() => { palette(); draw(); }).observe(document.documentElement, {attributeFilter: ['data-theme']});
})();
