'use strict';
// Static articles work as a linked sequence without JS. With JS, the rail becomes a tab list.
(() => {
  const section = document.querySelector('#lab');
  if (!section) return;
  const route = section.querySelector('.pass-route');
  const links = Array.from(section.querySelectorAll('[data-pass-link]'));
  const panels = links.map(a => document.getElementById(a.hash.slice(1)));
  if (!route || !links.length || panels.some(panel => !panel)) return;
  route.setAttribute('role','tablist');
  links.forEach((a,i) => {
    a.setAttribute('role','tab');
    a.setAttribute('aria-controls', panels[i].id);
    panels[i].setAttribute('role','tabpanel');
    panels[i].setAttribute('aria-labelledby',a.id);
    panels[i].tabIndex=0;
  });
  const select = (i,focus) => {
    links.forEach((a,j) => {
      a.setAttribute('aria-selected',String(j===i));
      a.tabIndex=j===i?0:-1;
      panels[j].hidden=j!==i;
    });
    if (focus) links[i].focus({preventScroll:true});
  };
  const initial=panels.findIndex(p=>('#'+p.id)===location.hash);
  select(initial<0?0:initial,false);
  window.addEventListener('hashchange',() => {
    const next=panels.findIndex(p=>('#'+p.id)===location.hash);
    if(next>=0) select(next,false);
  });
  links.forEach((a,i) => {
    a.addEventListener('click', e => {
      if(e.button!==0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey)return;
      e.preventDefault();select(i,false);
    });
    a.addEventListener('keydown', e => {
      let next;
      if(e.key==='ArrowRight')next=(i+1)%links.length;
      else if(e.key==='ArrowLeft')next=(i+links.length-1)%links.length;
      else if(e.key==='Home')next=0;
      else if(e.key==='End')next=links.length-1;
      else if(e.key===' ')next=i;
      else return;
      e.preventDefault();select(next,true);
    });
  });
})();

// Without scripting, cue links focus the native video controls; the transcript stays visible.
(() => {
  const film = document.querySelector('#pass-film');
  if (!film) return;
  const player = film.querySelector('video');
  const cues = Array.from(film.querySelectorAll('a[data-pass-time]'));
  if (!player || !cues.length) return;
  const reflect = () => {
    const active = cues.filter(link => Number(link.dataset.passTime) <= player.currentTime).pop();
    cues.forEach(link => {
      if (link === active && player.readyState > 0) link.setAttribute('aria-current', 'step');
      else link.removeAttribute('aria-current');
    });
  };
  let pending = null;
  const seek = () => {
    if (pending === null || player.readyState < 1) return;
    if (!player.seekable.length) return;
    const target = pending;
    player.currentTime = target;
    pending = null;
  };
  ['loadedmetadata','loadeddata','canplay','progress','playing'].forEach(name => player.addEventListener(name, seek));
  cues.forEach(link => link.addEventListener('click', event => {
    if (event.button !== 0 || event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
    if (!player.canPlayType('video/webm') || player.error) return;
    event.preventDefault();
    const bounds = player.getBoundingClientRect();
    if (bounds.bottom < 100 || bounds.top > window.innerHeight - 80) player.scrollIntoView({ block: 'center', behavior: 'instant' });
    pending = Number(link.dataset.passTime);
    seek();
    player.play().catch(() => { /* Keep native controls and all transcripts available. */ });
  }));
  player.addEventListener('timeupdate', reflect);
  player.addEventListener('loadedmetadata', reflect);
})();

// The labels are the four actual calls asserted by the engine's queue-order test.
// This is an explanatory score, not a simulator, and never invokes the application.
(() => {
  const score = document.querySelector('.batch-score');
  if (!score) return;
  const cells = [...score.querySelectorAll('[data-call]')], play = score.querySelector('.batch-play');
  const status = score.querySelector('.batch-status'), panel = score.closest('[data-pass-panel]');
  const names = ['Основная: работа 1.', 'Основная: работа 2.', 'Дополнительная: работа 1.', 'Дополнительная: работа 2.'];
  const reduced = window.matchMedia('(prefers-reduced-motion: reduce)');
  if (!panel || !play || !status || names.length !== cells.length) return;
  let call = -1, timer = null;
  const stop = () => { if (timer !== null) clearTimeout(timer); timer = null; };
  const button = () => { play.textContent = timer !== null ? 'Пауза' : call === 3 ? 'Повторить' : reduced.matches ? 'Следующий вызов' : call >= 0 ? 'Продолжить' : 'Показать порядок'; };
  const advance = () => {
    timer = null;
    if (document.hidden || panel.hidden) { button(); return; }
    call = (call + 1) % cells.length;
    cells.forEach((c, i) => { c.classList.toggle('is-read', i < call); c.classList.toggle('is-call', i === call); });
    status.textContent = (call + 1) + ' / ' + cells.length + ' · ' + names[call];
    if (call < cells.length - 1 && !reduced.matches) timer = setTimeout(advance, 1600);
    button();
  };
  play.addEventListener('click', () => { if (timer !== null) { stop(); button(); } else advance(); });
  const visibility = () => { if (document.hidden || panel.hidden) { stop(); button(); } };
  document.addEventListener('visibilitychange', visibility);
  new MutationObserver(visibility).observe(panel, {attributes:true, attributeFilter:['hidden']});
  reduced.addEventListener('change', () => { stop(); button(); });
  play.hidden = false; button();
})();

// Each engraving inks in once when its sheet is first seen or reselected.
// Branched sheets illuminate their alternatives together, not as a sequence.
(() => {
  const sheets = document.querySelectorAll('.pm-sheet');
  if (!sheets.length || !('IntersectionObserver' in window)) return;
  const seen = new IntersectionObserver(entries => {
    for (const entry of entries) entry.target.classList.toggle('sheet-in-view', entry.isIntersecting);
  }, {threshold:0});
  sheets.forEach(sheet => seen.observe(sheet));
})();
