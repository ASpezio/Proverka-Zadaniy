'use strict';
(()=>{
 const $=q=>document.querySelector(q),$$=q=>Array.from(document.querySelectorAll(q));
 const root=document.documentElement;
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
     figureCanvas.replaceChildren(copy);figureCanvas.classList.toggle('bp-dark',figure.classList.contains('blueprint'));figureCaption.textContent=figure.querySelector('figcaption')?.innerText||'';
     if(!figureView.open)figureView.showModal();
   });
 });figureView.addEventListener('close',()=>figureCanvas.replaceChildren());}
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

/* These enhancements never invoke the desktop API. With JS disabled the architecture
   nodes link to their corresponding plain-text explanations, and all topics are visible. */
(()=>{
 const qa=q=>Array.from(document.querySelectorAll(q));
 const nodes=qa('.trace-node'),panels=qa('.trace-detail'), notes=qa('[data-packet-note]');
 const atlas=document.querySelector('.packet-atlas'), play=atlas?.querySelector('.packet-run');
 const reduced=matchMedia('(prefers-reduced-motion: reduce)');
 let routeTimer=null, station=1;
 function control(running){
   if(!play)return;
   play.dataset.icon=running?'stop':reduced.matches?'next':'play';
   play.replaceChildren(document.createTextNode(running?'Остановить':reduced.matches?'Следующий узел':'Показать маршрут'));
   const mark=document.createElement('span');mark.setAttribute('aria-hidden','true');mark.textContent=running?'■':reduced.matches?'→':'▶︎';play.append(mark);
 }
 function halt(){clearTimeout(routeTimer);routeTimer=null;control(false)}
 function show(id,animate=false){
   station=Number(id);if(atlas)atlas.dataset.station=id;
   nodes.forEach(a=>{if(a.dataset.node===id)a.setAttribute('aria-current','step');else a.removeAttribute('aria-current')});
   panels.forEach(p=>{p.hidden=p.id!=='trace-'+id;p.classList.toggle('showing',!p.hidden&&animate)});
   notes.forEach(p=>{p.hidden=p.dataset.packetNote!==id});
 }
 if(nodes.length){
   const target=location.hash.match(/^#trace-([1-4])$/);show(target?.[1]||'1');
   if(play){
     play.hidden=false;control(false);
     play.addEventListener('click',()=>{
       if(routeTimer!==null){halt();return}
       if(reduced.matches){show(String(station%nodes.length+1));return}
       show('1');control(true);
       const advance=()=>{if(station>=nodes.length){halt();return}show(String(station+1),true);routeTimer=setTimeout(advance,station===nodes.length?2100:2200)};
       routeTimer=setTimeout(advance,1800);
     });
     reduced.addEventListener('change',halt);
     document.addEventListener('visibilitychange',()=>{if(document.hidden)halt()});
   }
 }
 nodes.forEach((a,i)=>{a.addEventListener('click',e=>{if(e.metaKey||e.ctrlKey||e.altKey||e.shiftKey)return;e.preventDefault();halt();show(a.dataset.node,true)});a.addEventListener('keydown',e=>{if(!['ArrowLeft','ArrowRight','Home','End'].includes(e.key))return;e.preventDefault();halt();const n=e.key==='Home'?0:e.key==='End'?nodes.length-1:(i+(e.key==='ArrowRight'?1:-1)+nodes.length)%nodes.length;nodes[n].focus();show(nodes[n].dataset.node,true)})});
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
     start=desktop?Math.min(1,base*(i===0?.97:i===4?.94:1.04)):base,
     end=desktop?Math.min(Math.max(base*(i===4?1.26:1.69),.76),1):
        Math.min(1,Math.max(g.w/([562,560,317,625,590][i]),g.h/g.ih)),
     t=desktop?smooth(clamp((local-(i===0?0:.03))/(i===0?.85:.78),0,1)):1,
     k=start+(end-start)*t, ax=.5+((!desktop&&i===4?.331:!desktop&&i===0?.479:g.fx)-.5)*t,ay=.5+((!desktop&&i===4?.535:g.fy)-.5)*t,iw=g.iw*k,ih=g.ih*k;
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
   g.path.style.strokeDasharray='1';g.path.style.strokeDashoffset=String(1-(desktop?clamp(.24+local*1.6,0,1):1));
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
 const go=i=>{const y=scrollY+root.getBoundingClientRect().top-head+travel*(i+.22)/panes.length;scrollTo({top:y,behavior:'instant'})};
 beats.forEach((a,i)=>a.addEventListener('click',e=>{if(!query.matches||e.ctrlKey||e.metaKey||e.shiftKey||e.altKey||e.button!==0)return;e.preventDefault();go(i);history.replaceState(null,'','#scene-'+(i+1));}));
 const syncHash=()=>{const m=/^#scene-([1-5])$/.exec(location.hash);if(m&&query.matches)go(+m[1]-1)};
 addEventListener('scroll',tick,{passive:true});addEventListener('resize',measure);addEventListener('hashchange',syncHash);
 query.addEventListener('change',measure);measure();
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
