/* A chapter photograph always points to the original file. The inspector is progressive
   enhancement only: no API, uploaded material, external data, or third-party viewer. */
(() => {
  const links = Array.from(document.querySelectorAll('.specimen-open'));
  if (!links.length || !window.HTMLDialogElement ||
      typeof HTMLDialogElement.prototype.showModal !== 'function') return;
  const node = (tag, cls, label) => {
    const n = document.createElement(tag); n.className = cls;
    if (label) n.textContent = label;
    return n;
  };
  const dialog = node('dialog','chapter-glass'), bar = node('div','cg-tools');
  const title = node('h2','cg-title'), close = node('button','cg-close','Закрыть');
  const toggle = node('button','cg-zoom','Масштаб 1:1'), original = node('a','cg-original','PNG ↗');
  const stage = node('div','cg-scroll'), legend = node('p','cg-legend');
  const key = node('span','cg-key','Рамка: фрагмент из главы.'), note = node('span','cg-note');
  legend.append(key,note);
  const svgns = 'http://www.w3.org/2000/svg';
  function mapFor(image,crop) {
    // Measured at click time: mobile and desktop may show different parts of the same PNG.
    const r=image.getBoundingClientRect(), c=crop.getBoundingClientRect();
    const w=image.naturalWidth,h=image.naturalHeight;
    if (!r.width || !r.height || !w || !h) return null;
    const clamp=(n,lo,hi)=>Math.max(lo,Math.min(hi,n));
    const x=clamp((c.left-r.left)*w/r.width,0,w), y=clamp((c.top-r.top)*h/r.height,0,h);
    const right=clamp((c.right-r.left)*w/r.width,x,w), bottom=clamp((c.bottom-r.top)*h/r.height,y,h);
    const map=document.createElementNS(svgns,'svg');
    map.setAttribute('class','cg-region'); map.setAttribute('viewBox','0 0 '+w+' '+h);
    map.setAttribute('aria-hidden','true'); map.setAttribute('focusable','false');
    for (const style of ['cg-outer','cg-inner']) {
      const box=document.createElementNS(svgns,'rect');
      for (const [k,v] of Object.entries({x,y,width:right-x,height:bottom-y,class:style})) box.setAttribute(k,String(v));
      map.append(box);
    }
    return {map, x:(x+right)/2/w, y:(y+bottom)/2/h};
  }
  title.id = 'cg-heading'; legend.id = 'cg-description';
  dialog.setAttribute('aria-labelledby',title.id);
  dialog.setAttribute('aria-describedby',legend.id);
  stage.tabIndex = 0; stage.setAttribute('role','region'); stage.setAttribute('aria-label','Изображение; в масштабе 1:1 область можно прокручивать');
  toggle.type = close.type = 'button'; toggle.setAttribute('aria-pressed','false');
  original.target = '_blank'; original.rel = 'noopener noreferrer';
  bar.append(title,toggle,original,close); dialog.append(bar,stage,legend);
  document.body.append(dialog);
  let link, big, zoom = false, focusX = .5, focusY = .5;
  function paint() {
    toggle.setAttribute('aria-pressed',String(zoom));
    stage.classList.toggle('is-native',zoom);
    key.hidden = zoom || !stage.querySelector('.cg-region');
    toggle.textContent=zoom ? 'Вписать в окно' : 'Масштаб 1:1';
    if (!zoom) { stage.scrollTop = stage.scrollLeft = 0; return; }
    requestAnimationFrame(() => {
      if (!big || !dialog.open || !zoom) return;
      stage.scrollLeft = Math.max(0,focusX*big.clientWidth-stage.clientWidth/2);
      stage.scrollTop = Math.max(0,focusY*big.clientHeight-stage.clientHeight/2);
    });
  }
  links.forEach(l => {
    l.setAttribute('aria-haspopup','dialog');
    l.addEventListener('click',e => {
      if (e.button || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey || dialog.open) return;
      const frame = l.closest('figure'), thumb = l.querySelector('img');
      if (!frame || !thumb) return;
      e.preventDefault(); link = l; const view = getComputedStyle(frame);
      focusX = Number.parseFloat(view.getPropertyValue('--aim-x')) || .5;
      focusY = Number.parseFloat(view.getPropertyValue('--aim-y')) || .5;
      title.textContent = frame.querySelector('.specimen-title').textContent;
      note.textContent = thumb.alt;
      original.href = l.href; big = new Image(); big.alt = thumb.alt;
      big.width = Number(thumb.getAttribute('width')); big.height = Number(thumb.getAttribute('height'));
      big.addEventListener('load',paint,{once:true}); big.src = l.href;
      const sheet=node('div','cg-sheet');sheet.append(big);
      const box=mapFor(thumb,thumb.parentElement);
      if (box) {sheet.append(box.map);focusX=box.x;focusY=box.y;}
      stage.replaceChildren(sheet); zoom = false; paint(); dialog.showModal();
      close.focus({preventScroll:true});
    });
  });
  toggle.addEventListener('click',()=> { zoom = !zoom; paint(); });
  close.addEventListener('click',()=>dialog.close());
  dialog.addEventListener('close',()=> {
    stage.replaceChildren(); original.removeAttribute('href');
    if (link) link.focus({preventScroll:true});
    link = big = null; zoom = false;
  });
  dialog.addEventListener('click',e=>{
    if (e.target !== dialog) return;
    const r = dialog.getBoundingClientRect();
    if (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom) dialog.close();
  });
})();

/* Documentary image details; not a grading engine. No requests, persistence or untrusted strings. */
(() => {
  for (const root of document.querySelectorAll('.review-proof:not(.enhanced)')) {
    const track = root.querySelector('.proof-track');
    const tabs = Array.from(track.querySelectorAll('a[href^="#proof-"]'));
    const panels = Array.from(root.querySelectorAll('.proof-panel'));
    const ink = root.querySelector('.proof-ink');
    if (!ink || tabs.length !== panels.length || tabs.some((a,i)=>a.hash !== '#'+panels[i].id)) continue;
    track.setAttribute('role','tablist');
    tabs.forEach((tab,i)=>{
      tab.setAttribute('role','tab');
      tab.setAttribute('aria-controls',panels[i].id);
      panels[i].setAttribute('role','tabpanel');
      panels[i].setAttribute('aria-labelledby',tab.id);
      panels[i].tabIndex=0;
    });
    const set = (index, focus=false) => {
      tabs.forEach((tab,i)=>{
        const chosen=i===index;
        tab.setAttribute('aria-selected',String(chosen));
        tab.tabIndex=chosen ? 0 : -1;
        panels[i].hidden=!chosen;
      });
      if(focus) tabs[index].focus();
    };
    tabs.forEach((tab,i)=>{
      tab.addEventListener('click',e=>{ if(e.ctrlKey||e.shiftKey||e.metaKey||e.altKey) return; e.preventDefault(); set(i); });
      tab.addEventListener('keydown',e=>{
        const pick=({ArrowRight:(i+1)%tabs.length,ArrowLeft:(i-1+tabs.length)%tabs.length,Home:0,End:tabs.length-1})[e.key];
        if(pick===undefined) return; e.preventDefault(); set(pick,true);
      });
    });
    ink.hidden=false;
    ink.addEventListener('click',()=>{
      const hidden = root.classList.toggle('no-ink');
      ink.setAttribute('aria-pressed',String(!hidden));
    });
    const deepLink=()=>{const ix=tabs.findIndex(a=>a.hash===location.hash);if(ix>=0) set(ix)};
    set(0);deepLink();window.addEventListener('hashchange',deepLink);
    root.classList.add('enhanced');
  }
})();
/* Printed drawings and texts remain complete without JS. Labels correspond to source-code fragments. */
(() => {
  const io = 'IntersectionObserver' in window ? new IntersectionObserver(items => {
    items.forEach(item => {
      if (!item.isIntersecting) return;
      item.target.classList.add('md-seen');
      io.unobserve(item.target);
    });
  }, {threshold:.12}) : null;
  document.querySelectorAll('.micro-diagram').forEach(figure => {
    const list = figure.querySelector('.md-choices');
    if (!list) return;
    const tabs = Array.from(list.querySelectorAll('a'));
    const notes = Array.from(figure.querySelectorAll('.md-note'));
    const zones = Array.from(figure.querySelectorAll('[data-md-zone]'));
    if (!tabs.length || notes.length !== tabs.length || zones.length !== tabs.length ||
        tabs.some((a,i)=>a.hash!=='#'+notes[i].id)) return;
    list.setAttribute('role','tablist');
    const activate = (index, focus=false) => {
      for (let i=0;i<tabs.length;i++){
        const active=i===index;
        tabs[i].setAttribute('aria-selected',String(active)); tabs[i].tabIndex=active?0:-1;
        notes[i].hidden=!active; zones[i].classList.toggle('md-zone-on',active);
      }
      if (focus) tabs[index].focus();
    };
    tabs.forEach((tab,i)=>{
      tab.setAttribute('role','tab'); tab.setAttribute('aria-controls',notes[i].id);
      notes[i].setAttribute('role','tabpanel');notes[i].setAttribute('aria-labelledby',tab.id);notes[i].tabIndex=0;
      tab.addEventListener('click',e=>{
        if(e.ctrlKey||e.altKey||e.metaKey||e.shiftKey)return;
        e.preventDefault();activate(i);
      });
      tab.addEventListener('keydown',e=>{
        const next=({ArrowRight:(i+1)%tabs.length,ArrowLeft:(i+tabs.length-1)%tabs.length,ArrowDown:(i+1)%tabs.length,ArrowUp:(i+tabs.length-1)%tabs.length,Home:0,End:tabs.length-1})[e.key];
        if(next===undefined)return; e.preventDefault();activate(next,true);
      });
    });
    const fromLocation=()=>{ const i=tabs.findIndex(a=>a.hash===location.hash);if(i>=0)activate(i); };
    activate(0);fromLocation();window.addEventListener('hashchange',fromLocation);
    if(io) io.observe(figure);else figure.classList.add('md-seen');
  });
})();
