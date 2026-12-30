// The manual (docs/manual): theme, language switch, contents with search, larger pictures, copy buttons.
(() => {
    const $ = (s, el = document) => el.querySelector(s), $$ = (s, el = document) => [...el.querySelectorAll(s)];
    const root = document.documentElement, nav = $('#contents'), menu = $('.man-menu'), find = $('#find'), words = JSON.parse($('#man-words').textContent);

    $('.theme-toggle').addEventListener('click', () => {
        const next = root.dataset.theme === 'light' ? 'dark' : 'light';
        root.dataset.theme = next;
        try { localStorage.setItem('dg-theme', next); } catch {} // private window: the choice lasts for this page
    });

    // ------------------------------------------------------------ contents: where am I
    const links = new Map($$('a', nav).map(a => [a.hash.slice(1), a]));
    const parts = [...links.keys()].map(id => document.getElementById(id));
    let now = '';
    const spy = () => {
        const line = Math.min(170, innerHeight / 3), end = scrollY + innerHeight >= root.scrollHeight - 4;
        let cur = parts[0];
        for (const p of parts) {
            if (p.getBoundingClientRect().top <= line)
                cur = p;
        }
        if (end)
            cur = parts.at(-1);
        if (cur.id === now)
            return;
        now = cur.id;
        const chapter = cur.closest('.ch').id;
        for (const [id, a] of links) {
            const on = id === now || id === chapter;
            a.toggleAttribute('aria-current', on);
            if (on)
                a.setAttribute('aria-current', id === now ? 'location' : 'true');
            if (id === chapter)
                $$('li.open', nav).filter(l => l !== a.parentElement).forEach(l => l.classList.remove('open')), a.parentElement.classList.add('open');
        }
        const a = links.get(now), r = a.getBoundingClientRect(), n = nav.getBoundingClientRect();
        if (r.top < n.top + 60 || r.bottom > n.bottom - 40)
            nav.scrollTop += r.top - n.top - n.height / 3;
    };
    let waiting = false;
    addEventListener('scroll', () => {
        if (!waiting)
            requestAnimationFrame(() => { waiting = false; spy(); });
        waiting = true;
    }, {passive: true});
    addEventListener('resize', spy);
    spy();

    // a link to a chapter: fonts change the height of the text above it, so stay with it until the page is still
    if (location.hash) {
        const target = document.getElementById(decodeURIComponent(location.hash.slice(1)));
        const place = () => target?.scrollIntoView({behavior: 'instant'});
        const watch = new ResizeObserver(place), stop = () => watch.disconnect();
        watch.observe($('main'));
        for (const type of ['wheel', 'touchstart', 'keydown', 'pointerdown'])
            addEventListener(type, stop, {once: true, passive: true});
        addEventListener('load', () => { place(); setTimeout(stop, 2000); });
    }

    // ------------------------------------------------------------ search
    const plain = s => s.toLowerCase().replace(/[\u200c\u200f\u200e\u064b-\u0652]/g, '').replace(/ي/g, 'ی').replace(/ك/g, 'ک')
        .replace(/[۰-۹]/g, d => '۰۱۲۳۴۵۶۷۸۹'.indexOf(d)).replace(/[\s-]+/g, ' ').trim();
    // the text of a part without the parts inside it, plus the descriptions of its pictures
    const texts = new Map(parts.map(p => {
        const c = p.cloneNode(true);
        $$('.sub-ch', c).forEach(s => s.remove());
        return [p.id, plain(c.textContent)];
    }));
    const hits = () => $$('a', nav).filter(a => !a.closest('[hidden]') && texts.get(a.hash.slice(1)).includes(plain(find.value)));
    find.addEventListener('input', () => {
        const q = plain(find.value);
        nav.classList.toggle('finding', Boolean(q));
        for (const li of $$('li', nav).reverse()) { // the inner ones first: a chapter stays when one of its parts does
            const own = texts.get($('a', li).hash.slice(1)).includes(q);
            li.hidden = Boolean(q) && !own && !$$('li', li).some(l => !l.hidden);
        }
        for (const p of $$(':scope > p:not(.man-none)', nav))
            p.hidden = $$('li', p.nextElementSibling).every(l => l.hidden);
        $('.man-none').hidden = $$('li', nav).some(l => !l.hidden);
    });
    find.addEventListener('keydown', e => {
        if (e.key === 'Enter' && plain(find.value))
            hits()[0]?.click();
    });

    // ------------------------------------------------------------ contents on a small screen
    const show = on => {
        nav.classList.toggle('show', on);
        menu.setAttribute('aria-expanded', on);
    };
    menu.addEventListener('click', () => show(!nav.classList.contains('show')));
    nav.addEventListener('click', e => e.target.closest('a') && show(false));
    addEventListener('keydown', e => {
        if (e.key === 'Escape' && nav.classList.contains('show')) {
            show(false);
            menu.focus();
        }
    });
    document.addEventListener('click', e => !e.target.closest('.man-nav, .man-menu') && show(false));

    // another language opens at the same place
    const langs = $('.lang-menu');
    langs.addEventListener('click', e => {
        const a = e.target.closest('a');
        if (a)
            a.hash = scrollY > 300 ? now : '';
    });
    document.addEventListener('click', e => !e.target.closest('.lang-menu') && (langs.open = false));
    langs.addEventListener('keydown', e => {
        if (e.key === 'Escape' && langs.open) {
            langs.open = false;
            $('summary', langs).focus();
        }
    });

    // ------------------------------------------------------------ pictures
    const box = $('.man-zoom'), stage = $('div', box);
    document.addEventListener('click', e => {
        const from = e.target.closest('.zoom');
        if (!from)
            return;
        const img = $$('img', from).find(i => i.offsetWidth).cloneNode();
        img.removeAttribute('class');
        img.loading = 'eager';
        img.classList.toggle('narrow', img.width < 1000);
        stage.replaceChildren(img);
        box.showModal();
    });
    box.addEventListener('click', e => e.target.closest('button, img') || e.target === box || e.target === stage ? box.close() : 0);

    // ------------------------------------------------------------ copy buttons
    for (const pre of $$('.code pre')) {
        const b = document.createElement('button');
        b.type = 'button';
        b.className = 'copy';
        b.innerHTML = '<svg aria-hidden="true"><use href="#i-copy"/></svg><svg aria-hidden="true"><use href="#i-check"/></svg>';
        b.setAttribute('aria-label', words.copy);
        b.addEventListener('click', async () => {
            await navigator.clipboard.writeText(pre.textContent.replace(/ +#.*$/gm, '')); // the commands without their comments
            b.classList.add('done');
            b.setAttribute('aria-label', words.copied);
            setTimeout(() => {
                b.classList.remove('done');
                b.setAttribute('aria-label', words.copy);
            }, 1600);
        });
        pre.parentElement.append(b);
    }
})();
