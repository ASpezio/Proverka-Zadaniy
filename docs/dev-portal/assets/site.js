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
    if(!out)return;out.replaceChildren();let q=norm(value);
    if(!entries.length){out.append(el('p','empty','Поисковый индекс недоступен. Все главы можно открыть через указатель тем.'));return}
    if(!q&&full)return;
    const tokens=q.split(' ').filter(Boolean);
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
 inp?.addEventListener('keydown',e=>{if(e.key==='ArrowDown'){const a=results.querySelector('a');if(a){e.preventDefault();a.focus()}}if(e.key==='Enter'){const a=results.querySelector('a');if(a){e.preventDefault();a.click()}}});
 d?.addEventListener('click',e=>{if(e.target===d){const r=d.getBoundingClientRect();if(e.clientX<r.left||e.clientX>r.right||e.clientY<r.top||e.clientY>r.bottom)d.close()}});
 document.addEventListener('keydown',e=>{const edit=e.target.closest?.('input,textarea,select,[contenteditable=true]');if(!edit&&(e.key==='/'&&!e.ctrlKey&&!e.altKey||e.key.toLowerCase()==='k'&&(e.ctrlKey||e.metaKey))){e.preventDefault();openSearch()}});
 const full=$('#full-q'),fullResults=$('#full-results'),index=$('.topic-index');
 if(full){full.value=new URLSearchParams(location.search).get('q')||'';const change=()=>{const hasQ=!!full.value.trim();if(index)index.hidden=hasQ&&entries.length>0;render(fullResults,full.value,true)};full.addEventListener('input',change);change()}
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
