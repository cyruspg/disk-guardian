// "Try the score": the same function the app uses (demo/ui/lib is a copy made by desktop/scripts/build-demo.mjs).
import {evaluate} from '../../demo/ui/lib/normalize.js';
import {issueText, num} from '../../demo/ui/lib/format.js';
import {_, setLanguage} from '../../demo/ui/lib/i18n.js';

setLanguage(document.documentElement.lang.slice(0, 2));
const {t, latin} = window.DGSite;

const lab = document.getElementById('score-lab');
const LEVEL = {good: ['good', 'Good'], warning: ['warn', 'Warning'], critical: ['crit', 'Critical']};
const value = name => Number(lab.querySelector(`input[name="${name}"]:checked`).value);

/** Numbers roll and new lines slide in, unless less motion is wanted. */
const gsap = matchMedia('(prefers-reduced-motion: no-preference)').matches ? window.gsap : null;
const shown = {score: Number(latin(lab.querySelector('.lab-score').textContent))};
let before = [];

function update() {
    const life = value('life');
    const h = evaluate({
        kind: 'ssd', media: 'ssd', bus: 'sata', smart_updated: 1, smart: {available: true, enabled: true, passed: true},
        counters: {reallocated: value('realloc'), pending: value('pending'), crc_errors: value('crc')}, attributes: [], life_remaining: life,
    });
    const [cls, label] = LEVEL[h.level] ?? LEVEL.good;
    lab.dataset.level = cls;
    const out = lab.querySelector('.lab-score');
    if (gsap)
        gsap.to(shown, {score: h.score, duration: 0.7, ease: 'power3.out', overwrite: true, onUpdate: () => { out.textContent = num(Math.round(shown.score)); }});
    else
        out.textContent = num(h.score);
    lab.querySelector('.chip').className = `chip chip-${cls}`;
    lab.querySelector('.chip span').textContent = _(label);
    lab.querySelector('.meter i').style.inlineSize = `${h.score}%`;
    lab.querySelector('.lab-issues').replaceChildren(...(h.issues.length ? h.issues : [null]).map(i => {
        const li = document.createElement('li');
        li.className = !i ? 'good' : i.scope === 'other' ? 'info' : i.severity === 'critical' ? 'crit' : 'warn';
        li.textContent = i ? issueText(i) + (i.scope === 'other' ? ` ${t('(does not lower the score)')}` : '') : _('No problems found');
        return li;
    }));
    const lines = [...lab.querySelectorAll('.lab-issues li')];
    const fresh = lines.filter(li => !before.includes(li.textContent));
    before = lines.map(li => li.textContent);
    if (gsap && fresh.length)
        gsap.from(fresh, {x: -18, autoAlpha: 0, duration: 0.45, stagger: 0.06, ease: 'power3.out'});
}

lab.addEventListener('change', update);
update();
