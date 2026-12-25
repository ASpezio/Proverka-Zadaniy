'use strict';
(()=>{
 const $=q=>document.querySelector(q),$$=q=>Array.from(document.querySelectorAll(q));
 const root=document.documentElement;
 const mast=$('.mast');
 if(mast && 'ResizeObserver' in window){
   new ResizeObserver(()=>root.style.setProperty('--mast-height',Math.ceil(mast.getBoundingClientRect().height)+'px')).observe(mast);
 }
 const currentTheme=()=>root.dataset.theme||(matchMedia('(prefers-color-scheme: dark)').matches?'dark':'light');
 const theme=$('.theme-toggle');
 function themeLabel(){if(!theme)return;const label=currentTheme()==='dark'?'Включить светлую тему':'Включить тёмную тему';theme.setAttribute('aria-label',label);theme.title=label;}
 theme?.addEventListener('click',()=>{root.dataset.theme=currentTheme()==='dark'?'light':'dark';try{localStorage.setItem('proverka-book-theme',root.dataset.theme)}catch{}themeLabel()});themeLabel();matchMedia('(prefers-color-scheme: dark)').addEventListener('change',themeLabel);
 const menu=$('#mobile-menu'),menuButton=$('.menu-toggle');
 function setMenu(v){if(!menu)return;menu.hidden=!v;menuButton?.setAttribute('aria-expanded',String(v));menuButton?.setAttribute('aria-label',v?'Закрыть меню':'Открыть меню');}
 menuButton?.addEventListener('click',()=>setMenu(menu.hidden));
 menu?.addEventListener('click', e=>{
   const a=e.target.closest('a[href]'); if(!a||e.defaultPrevented||e.metaKey||e.ctrlKey||e.altKey||e.shiftKey||e.button!==0)return;
   setMenu(false);
   if(a.hash&&a.origin===location.origin&&a.pathname===location.pathname){
     const t=document.getElementById(a.hash.slice(1)); if(t){t.setAttribute('tabindex','-1');t.focus({preventScroll:true});}
   }
 });
 addEventListener('hashchange',()=>setMenu(false));
 document.addEventListener('click',e=>{if(menu&&!menu.hidden&&!e.target.closest('.mast'))setMenu(false)});
 // Keep same-page navigation smooth even when the link spells out index.html
 // and the current page is the repository root. Component-specific tab clicks
 // are handled by their own listeners and never intercepted here.
 const samePath=p=>p.replace(/\/index\.html$/,'/');
 document.addEventListener('click',e=>{
   const a=e.target.closest?.('a[href]');
   if(!a||e.defaultPrevented||e.button!==0||e.ctrlKey||e.metaKey||e.shiftKey||e.altKey||a.hasAttribute('download')||a.target&&a.target!=='_self')return;
   let u;try{u=new URL(a.href,location.href)}catch{return}
   if(!u.hash||u.origin!==location.origin||samePath(u.pathname)!==samePath(location.pathname))return;
   let id;try{id=decodeURIComponent(u.hash.slice(1))}catch{return}
   const target=document.getElementById(id);if(!target||target.hidden||target.closest('[hidden]'))return;
   e.preventDefault();setMenu(false);
   if(location.hash!==u.hash)history.pushState(null,'',u.hash);
   if(!target.hasAttribute('tabindex'))target.setAttribute('tabindex','-1');
   target.focus({preventScroll:true});
   target.scrollIntoView({block:'start',behavior:matchMedia('(prefers-reduced-motion: reduce)').matches?'instant':'smooth'});
 });
 matchMedia('(min-width:761px)').addEventListener('change',e=>{if(e.matches)setMenu(false)});
 document.addEventListener('keydown',e=>{if(e.key==='Escape'&&menu&&!menu.hidden){setMenu(false);menuButton.focus()}});
 const norm=x=>(x||'').normalize('NFKC').toLowerCase().replace(/ё/g,'е').replace(/\s+/g,' ').trim();
 const entries=Array.isArray(window.BOOK_SEARCH)?window.BOOK_SEARCH.map(x=>({...x,H:norm(x.h),S:norm(x.s),T:norm(x.t)})):[];
 function score(e,tokens,q){let v=0;for(const t of tokens){const n=(e.H.includes(t)?16:0)+(e.S.includes(t)?5:0)+(e.T.includes(t)?2:0);if(!n)return 0;v+=n}return v+(e.H===q?100:0)+(e.H.startsWith(q)?12:0)+(e.T.includes(q)?3:0)}
 const el=(t,c,content)=>{const a=document.createElement(t);if(c)a.className=c;if(content!=null)a.textContent=content;return a};
 function render(out,value,full=false){
    if(!out)return;out.replaceChildren();let q=norm((value||'').slice(0,250));
    if(!entries.length){out.append(el('p','empty','Поисковый индекс недоступен. Все главы можно открыть через указатель тем.'));return}
    if(!q&&full)return;
    const tokens=q.split(' ').filter(Boolean).slice(0,16);
    let list=q?entries.map(e=>({e,r:score(e,tokens,q)})).filter(x=>x.r>0).sort((a,b)=>b.r-a.r).map(x=>x.e):entries.filter(e=>!e.u.includes('#'));
    if(!list.length){out.append(el('p','empty','Ничего не найдено. Попробуйте часть слова, имя модуля или более короткий запрос.'));return}
    let limit=full?list.length:Math.min(12,list.length);
    out.append(el('p','result-count',q?(limit===list.length?'Найдено: '+limit:'Показано '+limit+' из '+list.length):'Быстрый переход к главе'));
    const ul=el('ul','results');list.slice(0,limit).forEach(entry=>{
        const li=el('li'),a=el('a');a.href=entry.u;
        a.append(el('span','result-chapter','0'+entry.n+' / '+entry.s),el('strong','',entry.h));
        if(q&&entry.t){const i=entry.T.indexOf(tokens[0]);const from=Math.max(0,i-24),n=112;let excerpt=entry.t.substring(from,from+n);if(from)excerpt='…'+excerpt;if(from+n<entry.t.length)excerpt+='…';a.append(el('small','',excerpt))}
        a.addEventListener('click',()=>{if(d?.open)d.close()});li.append(a);ul.append(li);
    });out.append(ul);
 }
 const d=$('#find'),inp=$('#find-input'),results=$('#find-results'),trigger=$('.search-trigger');
 function openSearch(){const topic=$('#topic-q');if(topic){setMenu(false);topic.focus();topic.select();return}if(!d||!d.showModal){location.href='search.html';return}setMenu(false);if(!d.open)d.showModal();render(results,inp.value);inp.focus();inp.select()}
 trigger?.addEventListener('click',e=>{if(d?.showModal&&!e.ctrlKey&&!e.metaKey&&!e.shiftKey&&!e.altKey&&e.button===0){e.preventDefault();openSearch()}});
 inp?.addEventListener('input',()=>render(results,inp.value));
 inp?.addEventListener('keydown',e=>{if(e.key==='Escape'){e.preventDefault();d?.close();trigger?.focus();return}if(e.key==='ArrowDown'){const a=results.querySelector('a');if(a){e.preventDefault();a.focus()}}if(e.key==='Enter'){const a=results.querySelector('a');if(a){e.preventDefault();a.click()}}});
 d?.addEventListener('click',e=>{if(e.target===d){const r=d.getBoundingClientRect();if(e.clientX<r.left||e.clientX>r.right||e.clientY<r.top||e.clientY>r.bottom)d.close()}});
 document.addEventListener('keydown',e=>{const edit=e.target.closest?.('input,textarea,select,[contenteditable=true]');if(!edit&&(e.key==='/'&&!e.ctrlKey&&!e.altKey||e.key.toLowerCase()==='k'&&(e.ctrlKey||e.metaKey))){e.preventDefault();openSearch()}});
 const full=$('#full-q'),fullResults=$('#full-results'),index=$('.topic-index');
 if(full){full.value=(new URLSearchParams(location.search).get('q')||'').slice(0,250);const change=()=>{const hasQ=!!full.value.trim();if(index)index.hidden=hasQ&&entries.length>0;render(fullResults,full.value,true)};full.addEventListener('input',change);change()}
 $$('.prose pre').forEach(pre=>{
    if(!navigator.clipboard?.writeText)return;
    const row=el('div','codewrap'),b=el('button','copy-btn','Копировать');b.type='button';b.setAttribute('aria-label','Скопировать пример кода');b.setAttribute('aria-live','polite');pre.before(row);row.append(b,pre);
    b.addEventListener('click',async()=>{try{await navigator.clipboard.writeText(pre.textContent);b.textContent='Скопировано'}catch{b.textContent='Выделите код вручную'}setTimeout(()=>{b.textContent='Копировать'},1800)});
 });
 const figureView=$('#figure-view'),figureCanvas=$('#figure-canvas'),figureCaption=$('#figure-caption');
 if(figureView?.showModal){$$('.prose figure,.blueprint').forEach(figure=>{
   const svg=figure.querySelector('svg');if(!svg)return;
   const b=el('button','figure-btn','Увеличить схему');b.type='button';b.setAttribute('aria-haspopup','dialog');figure.append(b);
   b.addEventListener('click',()=>{
     const copy=svg.cloneNode(true),list=Array.from(copy.querySelectorAll('[id]')),remap=new Map(list.map(n=>[n.id,'large-'+n.id]));
     for(const n of [copy,...copy.querySelectorAll('*')]){
       if(n.hasAttribute('id')&&remap.has(n.id))n.id=remap.get(n.id);
       for(const key of ['aria-labelledby','aria-describedby'])if(n.hasAttribute(key))n.setAttribute(key,n.getAttribute(key).split(/\s+/).map(v=>remap.get(v)||v).join(' '));
       for(const attr of Array.from(n.attributes))if(attr.value.includes('url(#'))n.setAttribute(attr.name,attr.value.replace(/url\(#([^)]+)\)/g,(_,id)=>'url(#'+(remap.get(id)||id)+')'));
     }
     figureCanvas.replaceChildren(copy);figureCanvas.classList.toggle('is-drawing',figure.classList.contains('visual-drawing'));figureCanvas.classList.toggle('bp-dark',figure.classList.contains('blueprint'));figureCaption.textContent=figure.querySelector('figcaption')?.innerText||'';
     if(!figureView.open)figureView.showModal();
   });
 });figureView.addEventListener('close',()=>{if(!figureView.open)figureCanvas.replaceChildren()});}
 const headings=$$('.prose h2[id]'), outline=$$('.outline nav a');
 if(headings.length&&outline.length){
   let currentId=null;
   const active=id=>{
     let selected=null;outline.forEach(a=>{let key;try{key=decodeURIComponent(a.hash.slice(1))}catch{key=a.hash.slice(1)}if(key===id){a.setAttribute('aria-current','location');selected=a}else a.removeAttribute('aria-current')});
     if(currentId!==id&&selected){const box=selected.closest('.outline-stick');if(box&&!box.contains(document.activeElement)){const b=selected.getBoundingClientRect(),r=box.getBoundingClientRect();const margin=12;if(b.bottom>r.bottom-margin)box.scrollTop+=b.bottom-r.bottom+margin;else if(b.top<r.top+margin)box.scrollTop+=b.top-r.top-margin}}
     currentId=id;
   };
   let queued=false;const refresh=()=>{queued=false;let h=headings[0];for(const x of headings){if(x.getBoundingClientRect().top<=128)h=x;else break}active(h.id)};
   window.addEventListener('scroll',()=>{if(!queued){queued=true;requestAnimationFrame(refresh)}},{passive:true});refresh();
 }
})();

/* A single, silent time ruler follows the current stop. The caller owns the
   actual deadline; a paused / manually chosen screen never gets a decorative loop. */
function makeStageMeter(){
 const track=document.createElement('span'),ink=document.createElement('i');
 track.className='stage-time-rail';ink.className='stage-time-fill';
 track.setAttribute('aria-hidden','true');track.append(ink);
 let animation=null;
 const scale=n=>'scaleX('+Math.min(1,Math.max(0,n))+')';
 function mount(host){if(!host)return false;if(track.parentElement!==host)host.append(track);return true}
 function clear(){animation?.cancel();animation=null;track.remove()}
 return {
   clear,
   wait(host,ms,from=0,to=1){
     if(!mount(host))return clear();animation?.cancel();
     ink.style.transform=scale(to);
     animation=ink.animate([{transform:scale(from)},{transform:scale(to)}],{duration:ms,easing:'linear'});
   },
   position(host,value){
     if(!mount(host))return clear();animation?.cancel();animation=null;
     ink.style.transform=scale(value);
   }
 };
}

/* These enhancements never invoke the desktop API. With JS disabled the architecture
   nodes link to their corresponding plain-text explanations, and all topics are visible. */
(()=>{
 const qa=q=>Array.from(document.querySelectorAll(q));
 const nodes=qa('.trace-node'),panels=qa('.trace-detail'), notes=qa('[data-packet-note]');
 const atlas=document.querySelector('.packet-atlas'), play=atlas?.querySelector('.packet-run');
 const reduced=matchMedia('(prefers-reduced-motion: reduce)');
 let routeTimer=null,station=1,visible=false,wanted=true;
 const live=atlas?.querySelector('.trace-info'), nodeMeter=makeStageMeter();
 function control(running){
   if(!play)return;
   play.dataset.icon=running?'stop':reduced.matches?'next':'play';
   play.replaceChildren(document.createTextNode(running?'Пауза':reduced.matches?'Следующий узел':'Показать маршрут'));
   play.setAttribute('aria-pressed',String(running));
   if(live)live.setAttribute('aria-live',running?'off':'polite');
   const mark=document.createElement('span');mark.setAttribute('aria-hidden','true');mark.textContent=running?'■':reduced.matches?'→':'▶︎';play.append(mark);
 }
 function halt(manual=false){
   if(manual)wanted=false;
   clearTimeout(routeTimer);routeTimer=null;nodeMeter.clear();control(false);
 }
 function show(id,animate=false){
   station=Number(id);if(atlas)atlas.dataset.station=id;
   nodes.forEach(a=>{if(a.dataset.node===id)a.setAttribute('aria-current','step');else a.removeAttribute('aria-current')});
   panels.forEach(p=>{p.hidden=p.id!=='trace-'+id;p.classList.toggle('showing',!p.hidden&&animate)});
   notes.forEach(p=>{p.hidden=p.dataset.packetNote!==id});
 }
 function start(){
   if(!play||!visible||!wanted||reduced.matches||document.hidden||routeTimer!==null)return;
   control(true);
   const schedule=ms=>{routeTimer=setTimeout(advance,ms);nodeMeter.wait(nodes[station-1],ms)};
   const advance=()=>{
     if(!visible||!wanted||reduced.matches||document.hidden){halt();return}
     show(String(station%nodes.length+1),true);
     schedule(station===nodes.length?2450:2100);
   };
   schedule(station===nodes.length?2450:1900);
 }
 if(nodes.length){
   const target=location.hash.match(/^#trace-([1-4])$/);show(target?.[1]||'1');
   if(play){
     play.hidden=false;control(false);
     if(target)wanted=false; // respect a link to a specific node
     play.addEventListener('click',()=>{
       if(routeTimer!==null){halt(true);return}
       if(reduced.matches){show(String(station%nodes.length+1));return}
       wanted=true;start();
     });
     if('IntersectionObserver' in window){
       const io=new IntersectionObserver(entries=>{
         for(const entry of entries){visible=entry.isIntersecting;if(visible)start();else halt()}
       },{threshold:.18});io.observe(atlas);
     }else visible=true;
     reduced.addEventListener('change',()=>{if(reduced.matches)halt();else start()});
     document.addEventListener('visibilitychange',()=>{if(document.hidden)halt();else start()});
   }
 }
 nodes.forEach((a,i)=>{a.addEventListener('click',e=>{if(e.metaKey||e.ctrlKey||e.altKey||e.shiftKey)return;e.preventDefault();halt(true);show(a.dataset.node,true)});a.addEventListener('keydown',e=>{if(!['ArrowLeft','ArrowRight','Home','End'].includes(e.key))return;e.preventDefault();halt(true);const n=e.key==='Home'?0:e.key==='End'?nodes.length-1:(i+(e.key==='ArrowRight'?1:-1)+nodes.length)%nodes.length;nodes[n].focus();show(nodes[n].dataset.node,true)})});
 const heads=qa('.prose h2[id]'), links=qa('.side-links a[href*="#"]'), meter=document.querySelector('.read-meter i');
 if(heads.length){
   heads.forEach(h=>{const a=document.createElement('a');a.className='head-link';a.href='#'+h.id;a.textContent='#';a.setAttribute('aria-label','Постоянная ссылка: '+h.textContent);h.append(a)});
   qa('.prose > p').forEach(p=>{const as=p.querySelectorAll('a');if(as.length<2||Array.from(p.childNodes).some(n=>n.nodeType===3&&n.textContent.replace(/[\s·|,;]/g,''))||Array.from(as).some(a=>!(a.getAttribute('href')||'').startsWith('https://github.com/ASpezio/Proverka-Zadaniy/')))return;
      p.classList.add('source-row');const s=document.createElement('span');s.className='source-row-label';s.textContent='В коде';p.prepend(s)});
   let pending=false;const sync=()=>{pending=false;let current=heads[0];for(const h of heads){if(h.getBoundingClientRect().top<=135)current=h;else break}
      const key=location.pathname.split('/').pop()+'#'+current.id;links.forEach(a=>{if(a.getAttribute('href')===key)a.setAttribute('aria-current','location');else a.removeAttribute('aria-current')});
      const article=document.querySelector('.article-wrap');if(meter&&article){const r=article.getBoundingClientRect(), fraction=Math.max(0,Math.min(1,(innerHeight-r.top)/r.height));meter.style.transform='scaleX('+fraction+')'}};
   addEventListener('scroll',()=>{if(!pending){pending=true;requestAnimationFrame(sync)}},{passive:true});sync();
 }
})();

/* Product walkthrough: the user scrolls the actual document, not a synthetic wheel.
   Coordinates are fractions of the original project captures, not generated UI. */
(()=>{
 const root=document.querySelector('.story');if(!root)return;
 const stage=root.querySelector('.story-stage'), mast=document.querySelector('.mast'),
  panes=[...root.querySelectorAll('.story-scene')], beats=[...root.querySelectorAll('[data-beat]')],
  query=matchMedia('(min-width:851px) and (min-height:580px) and (prefers-reduced-motion:no-preference)');
 const clamp=(n,lo,hi)=>Math.max(lo,Math.min(hi,n)), smooth=f=>f*f*(3-2*f);
 const strip=root.querySelector('.route-strip'), counter=root.querySelector('[data-route-count]');
 const motion=matchMedia('(prefers-reduced-motion: reduce)');
 const pencilRuns=new WeakMap();
 // Two fine, slightly offset strokes on the ACTUAL captured detail. No flashing,
 // scaling, or filter on the photograph. Replay when the reader enters a scene.
 for(const pane of panes){
   const svg=pane.querySelector('.story-pencil'), path=svg?.querySelector('path');
   if(!path)continue;
   path.classList.add('pencil-first');
   const second=path.cloneNode(false);second.classList.remove('pencil-first');
   second.classList.add('pencil-second');second.setAttribute('transform','translate(0 3)');
   svg.append(second);
   const button=document.createElement('button');button.type='button';button.className='pencil-replay';
   button.title='Повторить выделение на снимке';button.setAttribute('aria-label',button.title);
   button.textContent='↻ Выделить';
   pane.querySelector('.tool-status > div')?.prepend(button);
   button.addEventListener('click',()=>drawPencil(pane,true));
 }
 function drawPencil(pane,force=false){
   const svg=pane?.querySelector('.story-pencil');
   if(!svg||motion.matches||typeof svg.getAnimations!=='function'||typeof svg.querySelector('path')?.animate!=='function')return;
   if(!force&&pencilRuns.has(pane))return;
   pencilRuns.set(pane,true);
   svg.getAnimations({subtree:true}).forEach(a=>a.cancel());
   const paths=[...svg.querySelectorAll('path')];
   paths.forEach((path,i)=>path.animate([
     {strokeDasharray:'1',strokeDashoffset:1,opacity:1},
     {strokeDasharray:'1',strokeDashoffset:0,opacity:1}
   ],{duration:i===0?620:420,delay:i*680+180,fill:'backwards',easing:'cubic-bezier(.36,.03,.24,1)'}));
 }
 const pencilObserver=new IntersectionObserver(entries=>{
   for(const e of entries)if(e.isIntersecting&&!query.matches)drawPencil(e.target);
 },{threshold:.35});
 panes.forEach(p=>pencilObserver.observe(p));
 motion.addEventListener('change',()=>{if(motion.matches)panes.forEach(p=>p.querySelector('.story-pencil')?.getAnimations({subtree:true}).forEach(a=>a.cancel()))});
 function markRoute(idx, progress){
   if(counter){counter.parentElement.hidden=false;counter.textContent=String(idx+1)}
   beats.forEach((a,i)=>i===idx?a.setAttribute('aria-current','step'):a.removeAttribute('aria-current'));
   if(strip)strip.style.setProperty('--route-line', String(Math.max(0,Math.min(1,progress))));
 }
 const locator=root.querySelector('.tool-locator'), locatorImage=locator?.querySelector('img'),
 locatorBox=locator?.querySelector('i'), locatorValue=locator?.querySelector('strong');
 let scheduled=false, active=-1, preview=-1, vh=0, head=0, travel=0, geom=[], locatorIndex=-1;
 const plan=(i,local)=>{
   const g=geom[i];if(!g||g.w<1||g.h<1)return;
   const desktop=query.matches, base=Math.min(1,g.w/g.iw,g.h/g.ih),
     // Opening: a whole viewer grows into its page. Later beats start nearer their subject.
     // The camera may move and crop, but never invent pixels above the original 1:1.
     start=desktop?(i===0?Math.min(1,Math.max(base,.76)):Math.min(1,base*(i===4?.94:1.04))):base,
     end=desktop?Math.min(Math.max(base*(i===4?1.26:1.69),.76),1):
        Math.min(1,Math.max(g.w/([562,560,317,625,590][i]),g.h/g.ih)),
     t=desktop?smooth(clamp((local-(i===0?0:.03))/(i===0?.85:.78),0,1)):1,
     k=start+(end-start)*t, ax=desktop&&i===0?g.fx:.5+((!desktop&&i===4?.331:!desktop&&i===0?.479:g.fx)-.5)*t,ay=desktop&&i===0?g.fy:.5+((!desktop&&i===4?.535:g.fy)-.5)*t,iw=g.iw*k,ih=g.ih*k;
   const xy=(len,dim,pos)=>dim<=len?(len-dim)/2:clamp(len*.5-dim*pos,len-dim,0);
   const tx=k>=.9999?Math.round(xy(g.w,iw,ax)):xy(g.w,iw,ax), ty=k>=.9999?Math.round(xy(g.h,ih,ay)):xy(g.h,ih,ay);
   g.cam.style.width=g.iw+'px';g.cam.style.transform='translate3d('+tx.toFixed(2)+'px,'+ty.toFixed(2)+'px,0) scale('+k.toFixed(5)+')';
   if(desktop && i===active && locatorImage && locatorBox && locatorValue){
    if(locatorIndex!==i){
     locatorIndex=i;
     const original=g.cam.querySelector('img');
     locatorImage.src=original.getAttribute('src');locatorImage.width=g.iw;locatorImage.height=g.ih;
    }
    const w=Math.min(1,g.w/iw),h=Math.min(1,g.h/ih);
    const coords=[Math.max(0,-tx/iw),Math.max(0,-ty/ih),w,h];
    ['left','top','width','height'].forEach((key,j)=>{locatorBox.style[key]=(coords[j]*100).toFixed(3)+'%'});
    const area=Math.round(w*h*100)+'%';if(locatorValue.textContent!==area)locatorValue.textContent=area;
   }
   // The annotation is drawn once per scene, independently of camera scroll.
   // At rest its strokes stay visible, even when the user stops scrolling.
 };
 function draw(){
  scheduled=false;
  if(!query.matches){
    // Linear (mobile/reduced-motion) layout retains ordinary links and scrolling.
    // The top third of the screen determines which caption is now being read.
    const line=head+Math.min(innerHeight*.3,210);let current=0;
    for(let i=1;i<panes.length;i++){if(panes[i].getBoundingClientRect().top>line)break;current=i}
    if(current!==active){active=current;markRoute(current,current/Math.max(1,panes.length-1))}
    return
  }
  const elapsed=head-root.getBoundingClientRect().top, p=clamp(elapsed/Math.max(1,travel),0,1)*panes.length,
    idx=Math.min(panes.length-1,Math.floor(p)), fraction=clamp(p-idx,0,1);
  if(idx!==active){
    active=idx;panes.forEach((s,i)=>{const selected=i===idx;s.classList.toggle('is-active',selected);s.inert=!selected;s.setAttribute('aria-hidden',String(!selected))});
    markRoute(idx,idx/Math.max(1,panes.length-1));
    drawPencil(panes[idx],true);
  }
  plan(idx,fraction);
  // A new document wipes in over the previous one, following scroll in either direction.
  const next=idx+1<panes.length && fraction>.82?idx+1:-1;
  if(preview!==next){if(preview!==-1)panes[preview].classList.remove('story-arriving');preview=next;if(next!==-1)panes[next].classList.add('story-arriving')}
  if(next!==-1){plan(next,0);panes[next].style.setProperty('--story-cut',((1-smooth((fraction-.82)/.18))*100).toFixed(2)+'%')}

 }
 function tick(){if(!scheduled){scheduled=true;requestAnimationFrame(draw)}}
 function measure(){
  vh=innerHeight;head=Math.round(mast.getBoundingClientRect().height);if(locator)locator.hidden=!query.matches;
  root.style.setProperty('--sy',vh+'px');root.style.setProperty('--smast',head+'px');
  root.classList.toggle('pin',query.matches);root.classList.add('camera-ready');active=-1;preview=-1;panes.forEach(s=>s.classList.remove('story-arriving'));
  if(!query.matches){panes.forEach(s=>{s.inert=false;s.removeAttribute('aria-hidden');s.classList.remove('is-active')});beats.forEach(a=>a.removeAttribute('aria-current'))}
  geom=panes.map(s=>{
   let area=s.querySelector('.story-screen').getBoundingClientRect(),data=s.dataset;
   return{w:area.width,h:area.height,iw:+data.width,ih:+data.height,fx:+data.fx,fy:+data.fy,cam:s.querySelector('.story-camera'),path:s.querySelector('.story-pencil path')};
  });
  if(!query.matches)panes.forEach((s,i)=>plan(i,1));
  travel=Math.max(1,root.offsetHeight-stage.offsetHeight);draw();
 }
 const go=(i,animate=true)=>{const y=scrollY+root.getBoundingClientRect().top-head+travel*(i+.22)/panes.length;scrollTo({top:y,behavior:animate&&!motion.matches?'smooth':'instant'})};
 beats.forEach((a,i)=>a.addEventListener('click',e=>{if(!query.matches||e.ctrlKey||e.metaKey||e.shiftKey||e.altKey||e.button!==0)return;e.preventDefault();go(i);history.replaceState(null,'','#scene-'+(i+1));const screen=panes[i]?.querySelector('.story-screen');if(screen?.animate&&!motion.matches){screen.getAnimations().filter(a=>!a.animationName).forEach(a=>a.cancel());screen.animate([{clipPath:'inset(0 100% 0 0)'},{clipPath:'inset(0 0 0 0)'}],{duration:420,easing:'cubic-bezier(.22,.72,.24,1)'})}}));
 const syncHash=()=>{const m=/^#scene-([1-5])$/.exec(location.hash);if(m&&query.matches)go(+m[1]-1,false)};
 // A guided, opt-in reading of the FIVE original screens: the same camera
 // and real page scroll as manual reading, with deliberate pauses to read.
 const guide=document.createElement('button');guide.type='button';guide.className='story-guide';
 guide.textContent='Показать ход';guide.setAttribute('aria-pressed','false');
 root.querySelector('.story-jumps')?.prepend(guide);
 let playing=false,guideFrame=0,guideStart=0,guideY=0;
 const stageMs=8000, guideMeter=makeStageMeter();
 const setGuide=on=>{playing=on;guide.setAttribute('aria-pressed',String(on));guide.textContent=on?'Остановить':'Показать ход'};
 function stopGuide(){if(!playing)return;cancelAnimationFrame(guideFrame);guideMeter.clear();setGuide(false)}
 function updateGuideButton(){stopGuide();guide.hidden=!query.matches}
 const guideTick=now=>{
   if(!playing)return;
   const elapsed=Math.max(0,now-guideStart),i=Math.min(panes.length-1,Math.floor(elapsed/stageMs));
   const phase=clamp((elapsed-i*stageMs)/stageMs,0,1);guideMeter.position(beats[i],phase);
   // A gentle push into the detail, hold it, then advance to the next screen.
   const local=phase<.32?.12+.61*smooth(phase/.32):phase<.79?.73:.73+.27*smooth((phase-.79)/.21);
   scrollTo({top:guideY+travel*(i+local)/panes.length,behavior:'instant'});
   if(elapsed>=stageMs*panes.length){stopGuide();return}
   guideFrame=requestAnimationFrame(guideTick);
 };
 guide.addEventListener('click',()=>{
   if(playing){stopGuide();return}
   if(!query.matches)return;
   guideY=scrollY+root.getBoundingClientRect().top-head;
   guideStart=performance.now();setGuide(true);guideFrame=requestAnimationFrame(guideTick);
 });
 addEventListener('wheel',stopGuide,{passive:true});addEventListener('touchstart',stopGuide,{passive:true});
 addEventListener('keydown',e=>{if(e.key==='Escape'||(['ArrowDown','ArrowUp','PageDown','PageUp','Home','End',' '].includes(e.key)&&e.target!==guide))stopGuide()});
 root.addEventListener('pointerdown',e=>{if(!e.target.closest('.story-guide'))stopGuide()});
 document.addEventListener('visibilitychange',()=>{if(document.hidden)stopGuide()});
 addEventListener('scroll',tick,{passive:true});addEventListener('resize',()=>{stopGuide();measure()});addEventListener('hashchange',()=>{stopGuide();syncHash()});
 query.addEventListener('change',()=>{updateGuideButton();measure()});updateGuideButton();measure();
 document.fonts.ready.then(()=>{measure();syncHash()});
})();

/* A chapter index first, a client-side search enhancement second. */
;(()=>{
 const page=document.querySelector('.ix-book');
 if(!page)return;
 const q=page.querySelector('#topic-q'),list=page.querySelector('#ix-list'),empty=page.querySelector('.ix-empty');
 const counter=page.querySelector('#ix-count'),clear=page.querySelector('.ix-clear'),reset=page.querySelector('.ix-reset'),select=page.querySelector('#ix-select');
 const tabs=Array.from(page.querySelectorAll('[data-filter]')),plates=Array.from(page.querySelectorAll('[data-plate]'));
 const norm=s=>s.toLowerCase().replace(/ё/g,'е');
 // Only common inflected subject names are folded. Filenames, commands and
 // arbitrary Russian fragments keep literal search semantics.
 function subjectKey(k){
   const m=/^(аттестаци|конфигураци|компиляци|инструкци)(?:я|ю|и|ей|ею|й|ям|ями|ях)$/.exec(k);
   return m?m[1]:k;
 }
 const source=new Map((window.BOOK_SEARCH||[]).map(r=>[r.u,r]));
 const chapters=Array.from(list.querySelectorAll('[data-group]')).map(group=>{
   const name=group.querySelector('h2').textContent,key=group.dataset.group;
   const rows=Array.from(group.querySelectorAll('.ix-row')).map(row=>{
     const link=row.querySelector('a'),strong=row.querySelector('strong'),note=row.querySelector('.ix-note');
     const title=strong.textContent,summary=note.textContent,body=source.get(link.getAttribute('href'))?.t||'';
     return {row,link,strong,note,title,summary,body,ts:norm(title+' '+summary),bs:norm(body),ns:norm(name)};
   });
   return {group,key,rows,name};
 });
 const allowed=new Set(chapters.map(c=>c.key)),motion=matchMedia('(prefers-reduced-motion: reduce)');
 const callbacks=Array.from(page.querySelectorAll('[data-query]'));
 let selected='all',lastText='',frame,hasRendered=false;
 const stem=n=>n%100>=11&&n%100<=14?'тем':n%10===1?'тема':n%10>=2&&n%10<=4?'темы':'тем';
 function marked(node,str,keys){
   if(!keys.length){if(node.textContent!==str||node.querySelector('mark'))node.textContent=str;return}
   // Compare plain normalized strings; the query is never HTML or an expression.
   const copy=norm(str),ranges=[];
   for(const k of keys){let i=0;while(i<copy.length){const at=copy.indexOf(k,i);if(at<0)break;ranges.push([at,at+k.length]);i=at+k.length}}
   ranges.sort((a,b)=>a[0]-b[0]);const merged=[];
   for(const [a,b] of ranges){const prev=merged[merged.length-1];if(prev&&a<=prev[1])prev[1]=Math.max(prev[1],b);else merged.push([a,b])}
   const frag=document.createDocumentFragment();let pos=0;
   for(const [a,b] of merged){if(pos<a)frag.append(str.slice(pos,a));const m=document.createElement('mark');m.textContent=str.slice(a,b);frag.append(m);pos=b}
   if(pos<str.length)frag.append(str.slice(pos));node.replaceChildren(frag);
 }
 function snippet(r,keys){
   // A concise author-written line is preferable to a text fragment, unless
   // the actual match is in the chapter body and invisible in its entry.
   const hiddenKey=keys.find(k=>!r.ts.includes(k)&&!r.ns.includes(k)&&r.bs.includes(k));
   if(!hiddenKey)return r.summary;
   const at=r.bs.indexOf(hiddenKey),body=r.body;
   let a=Math.max(0,at-44),b=Math.min(body.length,at+hiddenKey.length+78);
   if(a>0){const space=body.indexOf(' ',a);if(space>=0&&space<at)a=space+1}
   if(b<body.length){const space=body.lastIndexOf(' ',b);if(space>at+hiddenKey.length)b=space}
   return (a?'…':'')+body.slice(a,b)+(b<body.length?'…':'');
 }
 function nudge(el,large=false){
   if(motion.matches||!el?.animate)return;
   el.getAnimations().forEach(x=>x.cancel());
   el.animate([{opacity:.66,transform:large?'translateY(5px)':'translateY(2px)'},{opacity:1,transform:'none'}],{duration:large?200:130,easing:'ease-out'});
 }
 function save(mode){
   const url=new URL(location.href),text=q.value.trim();
   if(text)url.searchParams.set('q',text);else url.searchParams.delete('q');
   if(selected!=='all')url.searchParams.set('chapter',selected);else url.searchParams.delete('chapter');
   if(url.hash==='#ix-list'||url.hash.startsWith('#ix-'))url.hash='';
   if(url.href!==location.href)try{history[mode+'State'](null,'',url.href)}catch{}
 }
 function paint(reason){
   if(frame){cancelAnimationFrame(frame);frame=0}
   const text=norm(q.value.trim().slice(0,250)),keys=[...new Set(text.split(/\s+/).filter(Boolean).map(subjectKey))].slice(0,16);
   let count=0,total=0;const counts=new Map();
   for(const c of chapters){
     let matches=0;const inScope=selected==='all'||selected===c.key;
     for(const r of c.rows){
       const hit=keys.every(k=>r.ts.includes(k)||r.ns.includes(k)||r.bs.includes(k));
       if(hit)matches++;
       r.row.hidden=!hit;
       if(hit&&inScope&&(text!==lastText||reason!=='query'||!hasRendered)){marked(r.strong,r.title,keys);marked(r.note,snippet(r,keys),keys)}
     }
     counts.set(c.key,matches);total+=matches;if(inScope)count+=matches;
     c.group.hidden=!inScope||matches===0;
   }
   for(const t of tabs){
     const key=t.dataset.filter;
     t.querySelector('small').textContent=String(key==='all'?total:counts.get(key));
     if(key===selected)t.setAttribute('aria-current','true');else t.removeAttribute('aria-current');
   }
   select.value=selected;
   for(const opt of select.options){const key=opt.value;opt.textContent=(key==='all'?'Все главы':chapters.find(c=>c.key===key).name)+' ('+(key==='all'?total:counts.get(key))+')'}
   for(const p of plates){const visible=p.dataset.plate===selected,changed=p.hidden===visible;p.hidden=!visible;if(visible&&changed&&hasRendered)nudge(p,true)}
   const c=chapters.find(c=>c.key===selected);
   const desc=text?'По запросу: '+count+' '+stem(count):count+' '+stem(count);
   counter.textContent=desc+(c?' · '+c.name:'');
   clear.hidden=!q.value;reset.hidden=!text&&!c;empty.hidden=count!==0;
   if(hasRendered&&reason!=='initial')nudge(count?list:empty,reason==='chapter');
   hasRendered=true;lastText=text;
 }
 function load(){const params=new URLSearchParams(location.search),key=params.get('chapter');selected=allowed.has(key)?key:'all';q.value=(params.get('q')||'').slice(0,250);paint('initial')}
 function scope(key){if(key===selected)return;selected=allowed.has(key)?key:'all';save('push');paint('chapter')}
 for(const t of tabs)t.addEventListener('click',e=>{if(e.defaultPrevented||e.metaKey||e.ctrlKey||e.altKey||e.shiftKey||e.button!==0)return;e.preventDefault();scope(t.dataset.filter)});
 select.addEventListener('change',()=>scope(select.value));
 q.addEventListener('input',()=>{save('replace');if(frame)cancelAnimationFrame(frame);frame=requestAnimationFrame(()=>{frame=0;paint('query')})});
 q.addEventListener('keydown',e=>{
   if(e.key==='Escape'){e.preventDefault();q.value='';save('replace');paint('query');return}
   if(e.key==='ArrowDown'||e.key==='Enter'){if(frame)paint('query');const link=list.querySelector('.ix-group:not([hidden]) .ix-row:not([hidden]) a');if(link){e.preventDefault();if(e.key==='Enter')link.click();else link.focus()}}
 });
 clear.addEventListener('click',()=>{q.value='';save('replace');paint('query');q.focus()});
 reset.addEventListener('click',()=>{q.value='';selected='all';save('push');paint('chapter');q.focus()});
 for(const b of callbacks)b.addEventListener('click',()=>{selected='all';q.value=b.dataset.query;save('push');paint('chapter');q.focus();q.setSelectionRange(q.value.length,q.value.length)});
 addEventListener('popstate',load);load();
})();

/* The overview and detailed selector refer to the same ten real process
   plates. The seven primary handoffs form an optional guided sequence;
   the other three are independent processes, not the next steps. */
(()=>{
 const map=document.querySelector('.journey-map'),board=document.querySelector('.pm-board');
 if(!map||!board)return;
 const links=[...map.querySelectorAll('a[data-process]')];
 const radios=[...board.querySelectorAll('input[name=process-sheet]')];
 const sequence=[...map.querySelectorAll('.journey-track a[data-process]')];
 const reduced=matchMedia('(prefers-reduced-motion: reduce)');
 const controls=document.createElement('div');controls.className='journey-controls';
 const status=document.createElement('span');status.className='journey-status';
 const button=document.createElement('button');button.type='button';button.className='journey-toggle';
 controls.append(status,button);map.querySelector('.journey-caption')?.append(controls);
 // One clock drives the ink and the selection. Measure the actual number badges:
 // on a phone the rail is vertical; on the spread it turns between 04 and 05.
 const track=map.querySelector('.journey-track'),drawing=track.parentElement;
 const svgNS='http://www.w3.org/2000/svg';
 const makeSVG=(name,attrs)=>{const el=document.createElementNS(svgNS,name);for(const [k,v] of Object.entries(attrs))el.setAttribute(k,v);return el};
 const rail=makeSVG('svg',{'class':'journey-rail','aria-hidden':'true',focusable:'false'});
 const base=makeSVG('path',{'class':'journey-rail-base'});rail.append(base);
 const edges=sequence.slice(1).map(()=>{const el=makeSVG('path',{'class':'journey-rail-ink',pathLength:'1','stroke-dasharray':'1 1','stroke-dashoffset':'1'});rail.append(el);return el});
 const tip=makeSVG('circle',{'class':'journey-rail-tip',r:'3',visibility:'hidden'});rail.append(tip);
 drawing.insertBefore(rail,track);drawing.classList.add('journey-wired');
 const HOLD=2900,TRAVEL=1300,PERIOD=HOLD+TRAVEL, journeyMeter=makeStageMeter();
 let frame=0,alarm=0,playing=false,visible=false,wanted=true,elapsed=0,since=0,current=-1;
 let lengths=[],painted=0;
 function clock(){
   if(!playing)return elapsed;
   const delta=Math.max(0,performance.now()-since);
   if(current<0||current===edges.length)return Math.min(PERIOD,elapsed+delta);
   // If rendering stalls, finish the visible stroke instead of jumping to a
   // different card while the reader's last painted frame is still mid-edge.
   return elapsed<HOLD?Math.min(HOLD,elapsed+delta):Math.min(PERIOD,elapsed+Math.min(40,delta));
 }
 function paint(ms){
   painted=ms;
   const fraction=Math.min(1,Math.max(0,(ms-HOLD)/TRAVEL));
   // A gentle start and finish; the selected node never leads the moving tip.
   const p=fraction*fraction*(3-2*fraction);
   edges.forEach((edge,i)=>edge.setAttribute('stroke-dashoffset',i<current?'0':i===current?String(1-p):'1'));
   if(current>=0&&current<edges.length&&lengths[current]&&p>0&&p<1){
     const pt=edges[current].getPointAtLength(lengths[current]*p);
     tip.setAttribute('cx',pt.x);tip.setAttribute('cy',pt.y);tip.setAttribute('visibility','visible');
   }else tip.setAttribute('visibility','hidden');
 }
 function measure(){
   const box=rail.getBoundingClientRect();if(!box.width||!box.height)return;
   const points=sequence.map(a=>{const b=a.querySelector('.journey-index').getBoundingClientRect();return [b.left-box.left+b.width/2,b.top-box.top+b.height/2,b.width/2]});
   const right=track.getBoundingClientRect().right-box.left-3;
   const rowTurn=Math.abs(points[1][1]-points[0][1])<2;
   const paths=edges.map((edge,i)=>{
     const [x,y,r1]=points[i],[nx,ny,r2]=points[i+1],length=Math.hypot(nx-x,ny-y)||1;
     const dx=(nx-x)/length,dy=(ny-y)/length;
     // Stop at the visible rim, not behind the opaque badge: first contact is arrival.
     let d=`M ${x+dx*r1} ${y+dy*r1} L ${nx-dx*r2} ${ny-dy*r2}`;
     if(rowTurn&&i===3){const r=Math.min(18,(ny-y)/3,(right-Math.max(x,nx))/2);
       d=`M ${x+r1} ${y} H ${right-r} Q ${right} ${y} ${right} ${y+r} V ${ny-r} Q ${right} ${ny} ${right-r} ${ny} H ${nx+r2}`;}
     edge.setAttribute('d',d);return d;
   });
   base.setAttribute('d',paths.join(' '));lengths=edges.map(e=>e.getTotalLength());paint(painted);
 }
 if('ResizeObserver'in window){const ro=new ResizeObserver(measure);ro.observe(track);ro.observe(drawing)}
 window.addEventListener('resize',measure);document.fonts?.ready.then(measure);
 function sync(key=radios.find(r=>r.checked)?.id){
   links.forEach(l=>'pm-'+l.dataset.process===key?l.setAttribute('aria-current','step'):l.removeAttribute('aria-current'));
   current=sequence.findIndex(l=>'pm-'+l.dataset.process===key);
   status.textContent=current>=0?'Этап '+(current+1)+' из '+sequence.length:'Отдельный процесс';
   map.querySelectorAll('[data-context]').forEach(p=>{p.hidden='pm-'+p.dataset.context!==key});
   elapsed=0;since=performance.now();paint(0);
 }
 function reflect(){
   button.setAttribute('aria-pressed',String(playing));
   button.textContent=reduced.matches?'Следующий этап':playing?'Пауза':'Автопоказ';
   map.classList.toggle('journey-playing',playing);
 }
 function stop(manual=false){
   if(manual)wanted=false;
   if(playing){const ms=clock();playing=false;if(ms>=PERIOD)advance();else{elapsed=ms;paint(ms)}}
   clearTimeout(alarm);cancelAnimationFrame(frame);journeyMeter.clear();alarm=frame=0;reflect();
 }
 function choose(link,selectPlate=true){const radio=radios.find(r=>r.id==='pm-'+link.dataset.process);
   if(!radio)return false;if(selectPlate)radio.checked=true;sync(radio.id);return true}
 // The animated overview is independent of the detailed manual reading pane.
 function advance(selectPlate=false){choose(sequence[(current+1)%sequence.length],selectPlate)}
 function tick(){
   if(!playing)return;
   if(!visible||!wanted||reduced.matches||document.hidden){stop();return}
   let ms=clock();elapsed=ms;since=performance.now();
   if(ms>=PERIOD){
     // The final endpoint, active badge, counter and context card change in the
     // same paint. After 07 the next pass starts at 01; it is not an eighth edge.
     advance();ms=0;
   }
   if(current===edges.length||current<0||ms<HOLD){
     const until=current===edges.length||current<0?PERIOD:HOLD;
     journeyMeter.wait(sequence[current],until-ms,ms/PERIOD,until/PERIOD);
     alarm=setTimeout(tick,until-ms);return;
   }
   journeyMeter.position(sequence[current],ms/PERIOD);paint(ms);frame=requestAnimationFrame(tick);
 }
 function start(){
   if(playing||!visible||!wanted||reduced.matches||document.hidden)return;
   since=performance.now();playing=true;reflect();tick();
 }
 // Any deliberate selection or reading interaction holds the chosen plate,
 // including clicking the already-selected radio. Nothing resumes on scroll.
 radios.forEach(r=>{r.addEventListener('change',()=>{stop(true);sync()});r.addEventListener('click',()=>stop(true))});
 links.forEach(l=>l.addEventListener('click',e=>{
   stop(true);
   if(e.button||e.metaKey||e.ctrlKey||e.shiftKey||e.altKey)return;
   const radio=radios.find(r=>r.id==='pm-'+l.dataset.process);
   if(!radio)return;e.preventDefault();choose(l);
   board.scrollIntoView({block:'start',behavior:reduced.matches?'instant':'smooth'});radio.focus({preventScroll:true});
 }));
 board.addEventListener('pointerdown',()=>stop(true));
 board.addEventListener('focusin',()=>stop(true));
 map.addEventListener('focusin',e=>{if(e.target!==button)stop(true)});
 map.querySelector('.journey-context')?.addEventListener('pointerdown',()=>stop(true));
 button.addEventListener('click',()=>{
   if(reduced.matches){stop(true);advance(true);return}
   if(playing){stop(true);return}
   wanted=true;start();
 });
 if('IntersectionObserver' in window){
   const io=new IntersectionObserver(items=>{for(const entry of items){
     visible=entry.isIntersecting; if(visible){map.classList.add('journey-visible');start()}else stop();
   }},{threshold:.2});io.observe(map);
 }else{visible=true;wanted=false;map.classList.add('journey-visible')}
 reduced.addEventListener('change',()=>{stop();start()});
 document.addEventListener('visibilitychange',()=>{if(document.hidden)stop();else start()});
 sync();measure();reflect();
})();

/* The first-scene exhibit explains a real recorded case; it never runs the
   local app. Automatic emphasis yields permanently to the reader's selection. */
(()=>{
 const root=document.querySelector('#proof-exhibit');if(!root)return;
 const drawing=root.querySelector('.ex-drawing svg')||root.querySelector('svg.ex-drawing');
 if(drawing){const original=drawing.getAttribute('viewBox');const small=matchMedia('(max-width: 610px)');const resize=()=>drawing.setAttribute('viewBox',small.matches?'84 26 605 505':original);small.addEventListener('change',resize);resize()}

 const scenes=[
  ['Файл варианта 4','В карточке указан исходный TXT-файл студента. Условное изображение листа выше передаёт его имя, а не содержимое работы.'],
  ['Три строки рубрики','В разборе видны баллы по каждому критерию: расчёт скидки 4 из 4, итоговая стоимость 4 из 4, проверка результата 2 из 2.'],
  ['Довод о скидке 45% не подтверждён','Модель сослалась на скидку 45%. В исходном условии варианта 4 указано 5%; в карточке этот довод помечен как не подтверждённый текстом.'],
  ['Решение остаётся за преподавателем','После сверки в разборе показана «5». Внизу карточки преподаватель выбирает оценку; само наличие рекомендации ещё не запись в журнале.']
 ];
 const tabs=[...root.querySelectorAll('button[data-target]')],play=root.querySelector('.ex-play'),details=root.querySelector('.ex-detail'),number=root.querySelector('.ex-id span');
 const targets=[...root.querySelectorAll('[data-proof-layer]')], sheetMeter=makeStageMeter(), layerMs=4800;
 const reduced=matchMedia('(prefers-reduced-motion: reduce)');
 let i=2,timer=null,visible=false,wanted=true;
 function show(next){i=(next+scenes.length)%scenes.length;root.dataset.step=String(i);
   const origin=root.querySelector('.ex-origin');const pic=origin.querySelector('img');const separate=i===3;const file=separate?'assets/media/report-teacher.png':'assets/media/report-dark.png';origin.href=file;pic.src=file;pic.alt=separate?'Оценка преподавателя в отдельной учебной карточке':'Исходный снимок карточки проверки';origin.querySelector('.ex-thumb-name').textContent=separate?'Учебная карточка · весь экран →':'Фрагмент карточки · весь экран →';
   number.textContent=String(i+1).padStart(2,'0');details.querySelector('b').textContent=scenes[i][0];details.querySelector('span').textContent=scenes[i][1];
   tabs.forEach((b,j)=>b.setAttribute('aria-pressed',String(i===j)));
   targets.forEach(t=>{const selected=Number(t.dataset.proofLayer)===i;t.setAttribute('aria-pressed',String(selected));t.setAttribute('tabindex',selected?'0':'-1')});
   if(!reduced.matches&&details.animate){details.getAnimations().forEach(a=>a.cancel());details.animate([{opacity:.5,transform:'translateY(4px)'},{opacity:1,transform:'none'}],{duration:290,easing:'cubic-bezier(.2,.7,.25,1)'})}
 }
 function reflect(){
   root.dataset.playing=String(timer!==null);play.setAttribute('aria-pressed',String(timer!==null));
   details.setAttribute('aria-live',timer!==null?'off':'polite');
   play.textContent=reduced.matches?'→':timer!==null?'Ⅱ':'▷';
   play.setAttribute('aria-label',reduced.matches?'Следующий слой':timer!==null?'Остановить показ':'Включить показ');
 }
 function stop(manual=false){if(manual)wanted=false;if(timer!==null)clearTimeout(timer);timer=null;sheetMeter.clear();reflect()}
 function start(){if(timer!==null||!visible||!wanted||reduced.matches||document.hidden)return;
   const schedule=()=>{timer=setTimeout(tick,layerMs);sheetMeter.wait(tabs[i],layerMs)};
   const tick=()=>{if(!visible||!wanted||reduced.matches||document.hidden){stop();return}show(i+1);schedule()};
   schedule();reflect()
 }
 function select(n){stop(true);show(n)}
 function navigate(e,n,focus){
   if(!['ArrowLeft','ArrowRight','Home','End'].includes(e.key))return;
   e.preventDefault();const next=e.key==='Home'?0:e.key==='End'?scenes.length-1:(n+(e.key==='ArrowRight'?1:-1)+scenes.length)%scenes.length;
   select(next);focus(next)
 }
 tabs.forEach((b,j)=>{b.addEventListener('click',()=>select(j));b.addEventListener('keydown',e=>navigate(e,j,n=>tabs[n].focus()))});
 targets.forEach(t=>{
   const n=Number(t.dataset.proofLayer),kind=t.classList.contains('plane')?'.plane':'.ex-callout';
   t.addEventListener('click',()=>select(n));
   t.addEventListener('keydown',e=>{
     if(e.key==='Enter'||e.key===' '){e.preventDefault();if(!e.repeat)select(n);return}
     navigate(e,n,next=>drawing.querySelector(kind+'[data-proof-layer="'+next+'"]').focus())
   })
 });
 play.addEventListener('click',()=>{if(reduced.matches){stop(true);show(i+1);return}if(timer!==null){stop(true);return}wanted=true;start()});
 root.addEventListener('focusin',e=>{if(e.target!==play)stop(true)});
 root.addEventListener('pointerdown',e=>{if(e.target.closest('[data-proof-layer],button[data-target],a'))stop(true)});
 root.querySelector('.ex-tour')?.addEventListener('click',e=>{if(e.button||e.ctrlKey||e.metaKey||e.shiftKey||e.altKey)return;const target=document.getElementById('walkthrough');if(!target)return;e.preventDefault();stop(true);target.scrollIntoView({block:'start',behavior:reduced.matches?'instant':'smooth'});history.replaceState(null,'','#walkthrough')});
 reduced.addEventListener('change',()=>{stop();start()});document.addEventListener('visibilitychange',()=>{if(document.hidden)stop();else start()});
 if('IntersectionObserver' in window){new IntersectionObserver(es=>{for(const e of es){visible=e.isIntersecting;if(visible)start();else stop()}},{threshold:.25}).observe(root)}else{visible=true;wanted=false}
 show(2);reflect();
})();

/* A real native <details> stays a native disclosure. Animate its actual height,
   including closing, without converting the contents into a simulated widget. */
(()=>{
 const motion=matchMedia('(prefers-reduced-motion: reduce)');
 const active=new Map();
 function finish(details,state){if(active.get(details)!==state)return;active.delete(details);state.animation.cancel();details.open=state.open;details.style.overflow=state.overflow;delete details.dataset.detailsTarget;}
 for(const details of document.querySelectorAll('.prose details, .pm-references, .pass-recovery')){
   const summary=details.querySelector(':scope > summary');if(!summary||typeof details.animate!=='function')continue;
   details.classList.add('details-motion');
   summary.addEventListener('click',e=>{
     if(e.defaultPrevented||e.button&&e.button!==0||e.ctrlKey||e.metaKey||e.shiftKey||e.altKey||e.target.closest('a,button,input,select,textarea'))return;
     if(motion.matches)return;
     e.preventDefault();
     const prev=active.get(details),opening=!(prev?.open??details.open),from=details.getBoundingClientRect().height,overflow=prev?.overflow??details.style.overflow;
     if(prev){active.delete(details);prev.animation.cancel();}
     details.open=opening;const to=details.getBoundingClientRect().height;
     // During closing the content remains visible until the collapse completes.
     if(!opening)details.open=true;
     if(Math.abs(to-from)<1){details.open=opening;details.style.overflow=overflow;delete details.dataset.detailsTarget;return;}
     details.dataset.detailsTarget=opening?'opened':'closed';details.style.overflow='hidden';
     const animation=details.animate([{height:from+'px'},{height:to+'px'}],{duration:Math.min(540,Math.max(320,270+Math.abs(from-to)*.2)),easing:'cubic-bezier(.2,.8,.2,1)',fill:'both'});
     const state={open:opening,animation,overflow};active.set(details,state);animation.onfinish=()=>finish(details,state);
   });
 }
 motion.addEventListener('change',()=>{if(motion.matches)for(const [d,state] of [...active])finish(d,state);});
})();

/* Bring the relationships in static engineering drawings into focus in reading
   order, without hiding any labels or delaying the reader's access to them. */
(() => {
 const motion=matchMedia('(prefers-reduced-motion: reduce)');
 if(!('IntersectionObserver' in window)||typeof Element.prototype.animate!=='function')return;
 const running=new Map();
 function stop(figure){(running.get(figure)||[]).forEach(a=>a.cancel());running.delete(figure)}
 const io=new IntersectionObserver(entries=>{
   for(const e of entries){
     const f=e.target;if(!e.isIntersecting){stop(f);continue}
     if(motion.matches||document.hidden||running.has(f))continue;
     const arrows=Array.from(f.querySelectorAll('.vd-line'));
     const steps=Array.from(f.querySelectorAll('.flow ol>li, :scope.flow ol>li'));
     const animations=arrows.map((n,i)=>n.animate([
       {opacity:1,strokeWidth:getComputedStyle(n).strokeWidth},
       {opacity:.85,stroke:'#b33b43',strokeWidth:'3.4px',offset:.46},
       {opacity:1,strokeWidth:getComputedStyle(n).strokeWidth}
     ],{duration:900,delay:Math.min(i*190,1800),easing:'ease-in-out'}));
     steps.forEach((n,i)=>animations.push(n.animate([
       {backgroundColor:'transparent'},{backgroundColor:'rgba(185,58,68,.10)',offset:.45},{backgroundColor:'transparent'}
     ],{duration:800,delay:Math.min(i*200,1600),easing:'ease-in-out'})));
     running.set(f,animations);
   }
 },{threshold:.18});
 document.querySelectorAll('.visual-drawing,.prose figure.flow').forEach(f=>io.observe(f));
 motion.addEventListener('change',()=>{if(motion.matches)for(const f of running.keys())stop(f)});
 document.addEventListener('visibilitychange',()=>{if(document.hidden)for(const f of running.keys())stop(f)});
})();

/* Original screenshots in the reader, without leaving the selected step. A plain link
   still works without JS. Dedicated diagram, gallery, and simulator controls keep
   their own handlers. Only same-site raster assets in our published media directory
   qualify: never turn arbitrary links, feature hotspots or external URLs into media. */
(() => {
  const box = document.getElementById('shot-glass');
  if (!box || typeof box.showModal !== 'function') return;
  const stage = box.querySelector('.sg-stage'), close = box.querySelector('.sg-close');
  const fit = box.querySelector('.sg-fit'), native = box.querySelector('.sg-pixels');
  const original = box.querySelector('.sg-original'), heading = box.querySelector('h2');
  const error = box.querySelector('.sg-error');
  const media = new URL('assets/media/', document.baseURI);
  const ownReader = 'dialog,.specimen-open,.tour-zoom,.cut-frame-open,.lh-original,[download]';
  let opener = null, picture = null;
  function imageURL(a) {
    if (!a || a.closest(ownReader)) return null;
    const url = new URL(a.href, document.baseURI);
    return url.origin === media.origin && url.pathname.startsWith(media.pathname) &&
      /\.(?:png|webp|jpe?g|gif|avif)$/i.test(url.pathname) ? url : null;
  }
  function mark(a) {
    if (!imageURL(a)) return;
    a.setAttribute('aria-haspopup','dialog');
    for (const attr of ['aria-label','title']) {
      const label = a.getAttribute(attr);
      if (label && /в новой вкладке/i.test(label)) a.setAttribute(attr,label.replace(/\s*в новой вкладке/ig,''));
    }
  }
  // The annotated full frame and its locator show real originals. Their controls
  // are siblings, so a plain overlay link cannot mask a step, slider, or hotspot.
  document.querySelectorAll('.story-screen,.tool-locator-plate').forEach(frame => {
    const img = frame.querySelector('img');
    if (!img || frame.querySelector('a,button,input,[role=button]')) return;
    const link = document.createElement('a'); link.className = 'sg-hit';
    link.setAttribute('aria-label','Рассмотреть полный экран приложения');
    const sync = () => { link.href = img.src; }; sync();
    // Only the locator swaps its image; currentSrc can lag behind the new src.
    if (frame.matches('.tool-locator-plate')) new MutationObserver(sync).observe(img,{attributes:true,attributeFilter:['src']});
    frame.append(link);
  });
  document.querySelectorAll('a[href]').forEach(mark);
  function paint(value) {
    stage.classList.toggle('sg-actual', value);
    fit.setAttribute('aria-pressed',String(!value)); native.setAttribute('aria-pressed',String(value));
    stage.scrollTop = 0; stage.scrollLeft = 0;
  }
  document.addEventListener('click', event => {
    if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey ||
        event.altKey || event.shiftKey || box.open) return;
    const a = event.target.closest?.('a[href]'), url = imageURL(a);
    if (!url) return;
    const nested = event.target.closest?.('button,input,select,textarea,[role=button]');
    if (nested && a.contains(nested)) return;
    event.preventDefault(); opener = a;
    const frame = a.closest('.story-scene,.journey-context-panel,figure');
    const thumb = a.querySelector('img') || (a.matches('.sg-hit') && a.parentNode.querySelector('img'));
    const alt = thumb?.alt?.trim() || '';
    const name = a.dataset.shotName || frame?.querySelector('h3,h4,.specimen-title')?.textContent ||
      a.closest('.spatial-block')?.querySelector('.spatial-desc-title')?.textContent ||
      alt || a.getAttribute('aria-label') || 'Снимок целиком';
    heading.textContent = name.trim().replace(/^Открыть (?:исходный (?:снимок|экран)|полный снимок):\s*/i,'');
    original.href = url.href; error.hidden = true;
    const img = new Image(); img.alt = alt || heading.textContent;
    img.draggable = false; picture = img; stage.replaceChildren(img);
    img.addEventListener('error', () => { if (picture === img) error.hidden = false; }, {once:true});
    paint(false); img.src = url.href;
    box.showModal(); close.focus({preventScroll:true});
  });
  fit.addEventListener('click', () => paint(false)); native.addEventListener('click', () => paint(true));
  close.addEventListener('click', () => box.close());
  box.addEventListener('keydown', e => {
    if (e.key === '/') e.stopPropagation();
  });
  box.addEventListener('click', e => {
    if(e.target !== box) return;
    const r = box.getBoundingClientRect();
    if(e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom) box.close();
  });
  box.addEventListener('close', () => {
    picture = null; stage.replaceChildren(); original.removeAttribute('href');
    if (opener?.isConnected) opener.focus({preventScroll:true}); opener = null;
  });
})();
