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
