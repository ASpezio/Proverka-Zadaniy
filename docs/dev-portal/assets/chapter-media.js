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
      const crop=thumb.closest('.specimen-crop');
      const box=crop && mapFor(thumb,crop);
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

/* One reader, one running diagram. Playback follows the viewport; manual choices win. */
(() => {
  const reduce = matchMedia('(prefers-reduced-motion: reduce)');
  const clocks = [];
  let active = null, tick = 0, pending = 0, due = 0, duration = 0;
  // A large drawing can be taller than a phone. Compare with the smaller of the two heights.
  function visible(clock) {
    const rect=clock.root.getBoundingClientRect();
    const visibleHeight=Math.max(0,Math.min(innerHeight,rect.bottom)-Math.max(0,rect.top));
    const maxHeight=Math.min(innerHeight,rect.height);
    return rect.width && maxHeight && visibleHeight/maxHeight >= .50 ? visibleHeight : 0;
  }
  function stop(){
    if(!active)return;
    clearTimeout(tick);
    active.left=Math.max(0,due-performance.now());
    active.freeze(duration-active.left);
    const previous=active;active=null;previous.paint();
  }
  function choose(preferred){
    const allowed=!document.hidden&&!reduce.matches&&!document.querySelector('dialog[open]');
    const candidates=allowed?clocks.filter(c=>!c.held&&visible(c)):[];
    const next=candidates.includes(preferred)?preferred:candidates.includes(active)?active:
      candidates.sort((a,b)=>visible(b)-visible(a))[0];
    if(next===active)return;
    stop();
    if(!next)return;
    active=next;next.paint();arm();
  }
  function arm(){
    const current=active;
    duration=current.interval();
    const remaining=current.left??duration;
    due=performance.now()+remaining;
    current.draw(duration,remaining);
    tick=setTimeout(()=>{
      if(active!==current)return;
      if(document.hidden||reduce.matches||!visible(current)||document.querySelector('dialog[open]')){choose();return;}
      current.step();current.left=null;arm();
    },remaining);
  }
  function schedule(){
    if(!pending)pending=requestAnimationFrame(()=>{pending=0;choose();});
  }
  const io = 'IntersectionObserver' in window ? new IntersectionObserver(items => {
    items.forEach(item => {
      if (!item.isIntersecting) return;
      item.target.classList.add('md-seen');
      io.unobserve(item.target);
    });
  }, {threshold:.12}) : null;
  const ns = 'http://www.w3.org/2000/svg';
  // Two pen passes: main stroke from the left, then a short returning stroke.
  // The underline follows the label's width rather than spanning the entire card.
  function pencil() {
    const svg=document.createElementNS(ns,'svg');
    Object.entries({viewBox:'0 0 120 8',preserveAspectRatio:'none','aria-hidden':'true',focusable:'false',class:'md-nib'}).forEach(([k,v])=>svg.setAttribute(k,v));
    for (const d of ['M2 4.7 C28 3.8 47 5.2 69 3.9 S101 2.8 118 3.6','M106 5.3 C94 5.5 77 5.6 62 6 S40 6.1 33 6.5']) {
      const line=document.createElementNS(ns,'path'); line.setAttribute('d',d); line.setAttribute('pathLength','1'); svg.append(line);
    }
    return svg;
  }
  function mount(figure,list,tabs,notes,zones,anchor,title){
    if (!tabs.length || notes.length !== tabs.length || (zones && zones.length !== tabs.length) ||
        tabs.some((a,i)=>a.hash!=='#'+notes[i].id)) return;
    list.setAttribute('role','tablist');
    const strip = document.createElement('div'), button = document.createElement('button');
    const glyph=document.createElement('i'), label=document.createElement('span'), dial=document.createElement('span');
    const marks=tabs.map(()=>document.createElement('i'));
    strip.className='md-transport'; button.type='button'; button.className='md-projector';
    glyph.className='md-transport-icon'; glyph.setAttribute('aria-hidden','true');
    dial.className='md-stops'; dial.setAttribute('aria-hidden','true'); dial.append(...marks);
    button.append(glyph,label);
    if(title?.id)button.setAttribute('aria-describedby',title.id);
    const line=document.createElement('span'), fill=document.createElement('span');line.className='md-time';
    line.setAttribute('aria-hidden','true');line.append(fill);
    strip.append(button,dial,line);
    anchor.after(strip);
    let at=0, motion=null;
    const resetLine=()=>{motion?.cancel();motion=null;};
    const clock={
      root:figure, held:false, left:null,
      // Compositor-only ink: no per-frame script or reflow. Duration and offset come
      // from the same deadline as the tab switch, including the remainder after a pause.
      draw:(total,remaining)=>{
        resetLine();
        if(reduce.matches||!fill.animate)return;
        motion=fill.animate([{transform:'scaleX(0)'},{transform:'scaleX(1)'}],{duration:total,easing:'linear',fill:'both'});
        motion.currentTime=total-remaining;
        if(document.timeline.currentTime!==null)motion.startTime=document.timeline.currentTime-(total-remaining);
      },
      freeze:elapsed=>{if(motion){motion.pause();motion.currentTime=elapsed;}},

      interval:()=>Math.max(5200,Math.min(11000,2600+notes[at].textContent.trim().split(/\s+/).length*100)),
      step:()=>select((at+1)%tabs.length),
      paint:()=>{
        const playing=active===clock;
        strip.dataset.state=playing?'playing':clock.held?'paused':'idle';
        label.textContent=reduce.matches?'Следующий фрагмент':playing?'Пауза':clock.held?'Продолжить показ':'Включить показ';
      }
    };
    const hold=()=>{
      if(active===clock)stop();
      clock.held=true;clock.paint();
    };
    const select=(index, focus=false)=>{
      at=index;
      tabs.forEach((tab,i)=>{
        const chosen=i===index;
        tab.setAttribute('aria-selected',String(chosen));tab.tabIndex=chosen?0:-1;
        notes[i].hidden=!chosen;zones?.[i].classList.toggle('md-zone-on',chosen);
        marks[i].classList.toggle('md-at',chosen);marks[i].classList.toggle('md-before',i<at);
      });
      if(focus)tabs[index].focus();
    };
    const manual=(i,focus=false)=>{hold();clock.left=null;resetLine();select(i,focus);};
    button.addEventListener('click',()=>{
      if(reduce.matches){manual((at+1)%tabs.length);return;}
      if(active===clock){hold();return;}
      clock.held=false;clock.paint();choose(clock);
    });
    tabs.forEach((tab,i)=>{
      if(zones){
        const name=document.createElement('b'); name.className='md-name';
        for(const child of Array.from(tab.childNodes)){if(child.nodeType===Node.TEXT_NODE)name.append(child);}
        name.append(pencil());tab.append(name);
      }
      tab.setAttribute('role','tab');tab.setAttribute('aria-controls',notes[i].id);
      notes[i].setAttribute('role','tabpanel');notes[i].setAttribute('aria-labelledby',tab.id);notes[i].tabIndex=0;
      tab.addEventListener('click',e=>{
        if(e.ctrlKey||e.altKey||e.metaKey||e.shiftKey)return;
        e.preventDefault();manual(i);
      });
      tab.addEventListener('keydown',e=>{
        const next=({ArrowRight:(i+1)%tabs.length,ArrowLeft:(i+tabs.length-1)%tabs.length,ArrowDown:(i+1)%tabs.length,ArrowUp:(i+tabs.length-1)%tabs.length,Home:0,End:tabs.length-1})[e.key];
        if(next===undefined)return; e.preventDefault();manual(next,true);
      });
    });
    figure.addEventListener('focusin',e=>{if(e.target!==button)hold();});
    figure.addEventListener('click',e=>{if(e.target.closest('.figure-btn,.proof-ink,.proof-caption a'))hold();});
    const fromLocation=()=>{ const i=tabs.findIndex(a=>a.hash===location.hash);if(i>=0)manual(i); };
    select(0);clock.paint();fromLocation();window.addEventListener('hashchange',fromLocation);
    clocks.push(clock);
  }
  for(const figure of document.querySelectorAll('.micro-diagram')){
    const list=figure.querySelector('.md-choices'),anchor=figure.querySelector('.md-layout');
    if(!list||!anchor)continue;
    mount(figure,list,Array.from(list.querySelectorAll('a')),Array.from(figure.querySelectorAll('.md-note')),
      Array.from(figure.querySelectorAll('[data-md-zone]')),anchor,figure.querySelector('figcaption strong[id]'));
    if(io)io.observe(figure);else figure.classList.add('md-seen');
  }
  for(const root of document.querySelectorAll('.review-proof:not(.enhanced)')){
    const list=root.querySelector('.proof-track'),tools=root.querySelector('.proof-tools'),ink=root.querySelector('.proof-ink');
    if(!list||!tools||!ink)continue;
    const tabs=Array.from(list.querySelectorAll('a[href^="#proof-"]')),panels=Array.from(root.querySelectorAll('.proof-panel'));
    if(!tabs.length||tabs.length!==panels.length||tabs.some((a,i)=>a.hash!=='#'+panels[i].id))continue;
    mount(root,list,tabs,panels,null,tools,root.querySelector('h3[id]'));
    ink.hidden=false;
    ink.addEventListener('click',()=>{ink.setAttribute('aria-pressed',String(!root.classList.toggle('no-ink')));});
    root.classList.add('enhanced');
  }
  if(!clocks.length)return;
  // Fonts, lazy photographs or expanded details can move a drawing without a scroll.
  if('IntersectionObserver' in window){
    const viewport=new IntersectionObserver(()=>choose(),{threshold:[0,.25,.5,.75,1]});
    clocks.forEach(c=>viewport.observe(c.root));
  }
  // Scrolling only queues one viewport measurement per frame, even on a long chapter.
  window.addEventListener('scroll',schedule,{passive:true});
  window.addEventListener('resize',schedule);
  window.addEventListener('pageshow',schedule);
  window.addEventListener('pagehide',stop);
  document.addEventListener('visibilitychange',()=>choose());
  document.addEventListener('toggle',e=>{if(e.target.tagName==='DIALOG')choose();},true);
  document.addEventListener('close',schedule,true);
  reduce.addEventListener('change',()=>{choose();clocks.forEach(c=>c.paint());});
  schedule();
})();

/* Trace the existing drawing. Do not invent connectors or alter measured data values.
   Each cue is brief, plays once per encounter and never hides the underlying figure. */
(() => {
  const reduce=matchMedia('(prefers-reduced-motion: reduce)');
  if (!('IntersectionObserver' in window) || !Element.prototype.animate) return;
  const ns='http://www.w3.org/2000/svg', runs=new Set();
  const play=(el,keyframes,timing)=>{
    const a=el.animate(keyframes,timing);runs.add(a);
    const remove=()=>runs.delete(a);a.onfinish=remove;a.oncancel=remove;
  };
  const cancel=()=>{for(const a of runs)a.cancel();runs.clear();};
  reduce.addEventListener('change',()=>{if(reduce.matches)cancel();});
  document.addEventListener('visibilitychange',()=>{if(document.hidden)cancel();});
  const options={threshold:.2};
  const io=new IntersectionObserver(items=>{
    for(const entry of items){
      if(!entry.isIntersecting||reduce.matches||document.hidden)continue;
      const figure=entry.target;io.unobserve(figure);
      const svg=figure.querySelector('svg');
      if(!svg)continue;
      if(!svg.getBoundingClientRect().width){
        // Narrow screens use the existing text version, not an unreadably shrunken drawing.
        figure.querySelectorAll('.visual-drawing-list dt').forEach((dt,i)=>play(dt,[{color:'var(--teal)'},{color:'var(--ink)'}],{duration:900,delay:140*i}));
        continue;
      }
      const key=svg.querySelector('title')?.id;
      if(key==='jr-chart-title'){
        svg.querySelectorAll('circle').forEach((dot,i)=>play(dot,[{strokeWidth:1},{strokeWidth:4,offset:.46},{strokeWidth:1}],{duration:640,delay:180*i}));
        continue;
      }
      if(key==='jr-distribution-title'){
        // Highlight the fixed bar ends. Never animate through made-up percentages.
        svg.querySelectorAll('rect[fill="#28746c"]').forEach((bar,i)=>play(bar,[{opacity:1},{opacity:.66,offset:.4},{opacity:1}],{duration:800,delay:200*i}));
        continue;
      }
      let paths=Array.from(svg.querySelectorAll('path'));
      if(key==='jr-date-rule-title')paths=paths.slice(-1); // deadline bracket, not the whole term
      if(key==='jr-flow-title'||key==='start-map-label')paths=paths.slice(0,1); // not each arrow tip
      paths.forEach((source,i)=>{
        const wire=document.createElementNS(ns,'path');
        // Insert beside the line so original boxes and labels remain on top.
        wire.setAttribute('d',source.getAttribute('d'));wire.setAttribute('pathLength','1');
        wire.setAttribute('aria-hidden','true');wire.setAttribute('class','ch-trace');
        source.after(wire);
        play(wire,[{strokeDashoffset:'.2',opacity:0},{opacity:1,offset:.12},{opacity:1,offset:.8},{strokeDashoffset:'-1',opacity:0}],{duration:930,delay:125*i,easing:'cubic-bezier(.26,.65,.38,1)'});
      });
    }
  },options);
  document.querySelectorAll('article.prose .visual-drawing,article.prose .chapter-plate').forEach(f=>io.observe(f));
})();
