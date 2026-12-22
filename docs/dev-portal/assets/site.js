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
 function openSearch(){if(!d||!d.showModal){location.href='search.html';return}setMenu(false);if(!d.open)d.showModal();render(results,inp.value);inp.focus();inp.select()}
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
   const active=id=>{outline.forEach(a=>{let key;try{key=decodeURIComponent(a.hash.slice(1))}catch{key=a.hash.slice(1)}if(key===id)a.setAttribute('aria-current','location');else a.removeAttribute('aria-current')})};
   let queued=false;const refresh=()=>{queued=false;let h=headings[0];for(const x of headings){if(x.getBoundingClientRect().top<=128)h=x;else break}active(h.id)};
   window.addEventListener('scroll',()=>{if(!queued){queued=true;requestAnimationFrame(refresh)}},{passive:true});refresh();
 }
})();

/* These enhancements never invoke the desktop API. With JS disabled the architecture
   nodes link to their corresponding plain-text explanations, and all topics are visible. */
(()=>{
 const qa=q=>Array.from(document.querySelectorAll(q));
 const nodes=qa('.trace-node'),panels=qa('.trace-detail'),line=document.querySelector('.trace-line');
 function show(id,animate=false){
   nodes.forEach(a=>{if(a.dataset.node===id)a.setAttribute('aria-current','step');else a.removeAttribute('aria-current')});
   panels.forEach(p=>{p.hidden=p.id!=='trace-'+id;p.classList.toggle('showing',!p.hidden&&animate)});
   if(line&&animate){line.classList.remove('is-moving');void line.offsetWidth;line.classList.add('is-moving')}
 }
 if(nodes.length){const target=location.hash.match(/^#trace-([1-4])$/);show(target?.[1]||'1');}
 nodes.forEach((a,i)=>{a.addEventListener('click',e=>{if(e.metaKey||e.ctrlKey||e.altKey||e.shiftKey)return;e.preventDefault();show(a.dataset.node,true)});a.addEventListener('keydown',e=>{if(!['ArrowLeft','ArrowRight','Home','End'].includes(e.key))return;e.preventDefault();const n=e.key==='Home'?0:e.key==='End'?nodes.length-1:(i+(e.key==='ArrowRight'?1:-1)+nodes.length)%nodes.length;nodes[n].focus();show(nodes[n].dataset.node,true)})});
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

/* The cover's page markers follow actual navigation; animations never hide the text,
   and no script changes the normal scrolling speed or intercepts a scroll gesture. */
(()=>{
 const stage=document.querySelector('.folio-stage');if(!stage)return;
 const app=stage.querySelector('#demo');
 if(app){app.tabIndex=-1;document.querySelector('.topnav a[href$="#demo"]')?.addEventListener('click',()=>app.focus({preventScroll:true}))}
 const meter=document.querySelector('.folio-read'),sections=Array.from(document.querySelectorAll('.paper-tabs a')).map(a=>[a,document.getElementById(a.hash.slice(1))]).filter(([,n])=>n);
 let pending=false;
 function update(){pending=false;const doc=document.documentElement;const max=doc.scrollHeight-doc.clientHeight;if(meter)meter.value=max>0?Math.max(0,Math.min(100,doc.scrollTop/max*100)):0;
   let selected=null;for(const [a,s] of sections){if(s.getBoundingClientRect().top<=Math.min(230,innerHeight/3))selected=a}
   sections.forEach(([a])=>{if(a===selected)a.setAttribute('aria-current','location');else a.removeAttribute('aria-current')});
 }
 function request(){if(!pending){pending=true;requestAnimationFrame(update)}}
 addEventListener('scroll',request,{passive:true});addEventListener('resize',request);update();
 if(!('IntersectionObserver' in window)||matchMedia('(prefers-reduced-motion:reduce)').matches)return;
 const observer=new IntersectionObserver(entries=>{for(const entry of entries){if(entry.isIntersecting){entry.target.classList.add('editor-enter');observer.unobserve(entry.target)}}},{rootMargin:'0px 0px -5% 0px'});
 document.querySelectorAll('#media,#chapters,#system-map,#lab,.end-cover').forEach(section=>observer.observe(section));
})();
