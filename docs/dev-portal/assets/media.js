/* The atlas remains readable without JavaScript. Only explicit play loads a GIF. */
(() => {
  const section = document.querySelector('#media.tour');
  if (!section) return;
  const tablist = section.querySelector('.tour-tabs');
  const tabs = Array.from(tablist.querySelectorAll('a[href^="#"]'));
  const panels = tabs.map(link => document.getElementById(link.hash.slice(1)));
  if (!tabs.length || panels.some(panel => !panel)) return;

  const select = (index, focus = false) => {
    tabs.forEach((tab, i) => {
      tab.setAttribute('aria-selected', String(i === index));
      tab.tabIndex = i === index ? 0 : -1;
      panels[i].hidden = i !== index;
    });
    if (focus) tabs[index].focus();
  };
  tablist.setAttribute('role', 'tablist');
  tabs.forEach((tab, i) => {
    tab.setAttribute('role', 'tab'); tab.setAttribute('aria-controls', panels[i].id);
    panels[i].setAttribute('role', 'tabpanel'); panels[i].tabIndex = 0;
    tab.addEventListener('click', event => {
      if (event.ctrlKey || event.metaKey || event.shiftKey || event.altKey || event.button) return;
      event.preventDefault(); select(i);
    });
    tab.addEventListener('keydown', event => {
      const n = tabs.length;
      const to = {ArrowLeft:(i+n-1)%n, ArrowRight:(i+1)%n, Home:0, End:n-1}[event.key];
      if (to !== undefined) {event.preventDefault(); select(to, true);}
      else if (event.key === ' ') {event.preventDefault(); select(i);}
    });
  });
  const fromHash = () => panels.findIndex(panel => '#'+panel.id === location.hash);
  select(Math.max(0, fromHash()));
  section.dataset.enhanced = '';
  addEventListener('hashchange', () => {const i = fromHash(); if (i >= 0) select(i);});

  const dialog = section.querySelector('.tour-dialog');
  if (!dialog || typeof dialog.showModal !== 'function') return;
  const canvas = dialog.querySelector('.tour-canvas');
  const caption = dialog.querySelector('#tour-dialog-caption');
  const title = dialog.querySelector('#tour-dialog-title');
  const toggle = dialog.querySelector('.tour-toggle');
  const original = dialog.querySelector('.tour-original');
  let active, frame, motion = false;

  function display(play) {
    motion = play;
    const img = new Image();
    const still = frame.querySelector('.tour-zoom');
    const playLink = frame.querySelector('.tour-play');
    img.src = play ? playLink.href : still.href;
    img.alt = play ? playLink.dataset.tourCaption : still.querySelector('img').alt;
    canvas.replaceChildren(img); original.href = img.src;
    caption.textContent = img.alt;
    toggle.textContent = play ? 'Остановить GIF' : 'Воспроизвести GIF';
    toggle.hidden = !active.classList.contains('tour-play');
  }
  section.querySelectorAll('.tour-zoom,.tour-play').forEach(link => {
    link.setAttribute('aria-haspopup','dialog');
    link.addEventListener('click', event => {
      if (event.ctrlKey || event.metaKey || event.shiftKey || event.altKey || event.button) return;
      event.preventDefault(); active = link; frame = link.closest('.tour-frame');
      title.textContent = frame.closest('.tour-panel').querySelector('.tour-notes h3').textContent;
      display(link.classList.contains('tour-play')); dialog.showModal();
    });
  });
  toggle.addEventListener('click', () => {if (active && frame) display(!motion);});
  dialog.addEventListener('close', () => {
    canvas.replaceChildren(); original.removeAttribute('href'); toggle.hidden = true; active?.focus({preventScroll:true}); active = frame = null; motion = false;
  });
  dialog.addEventListener('click', event => {
    if (event.target !== dialog) return;
    const r = dialog.getBoundingClientRect();
    if (event.clientX < r.left || event.clientX > r.right || event.clientY < r.top || event.clientY > r.bottom) dialog.close();
  });
})();
