/* «Живая строка», guide. All links and articles work before this enhancement. */
(() => {
  'use strict';
  const one = (selector, root = document) => root.querySelector(selector);
  const all = (selector, root = document) => Array.from(root.querySelectorAll(selector));
  const el = (tag, cls, label) => {const node = document.createElement(tag);node.className = cls;if(label)node.textContent = label;return node;};
  const current = one('.chapter-list .chapter-destination[aria-current="page"]');
  const article = one('.book-layout .prose');
  const localTopics = one('.mobile-toc nav');
  const chapters = all('.chapter-destination',one('.chapter-list')||document);
  if(article && current){
    const title = one(':scope > h1',article), intro = title?.nextElementSibling;
    if(title && intro?.tagName==='P'){
      const idx = String(chapters.indexOf(current)+1).padStart(2,'0');
      const opening = el('header','bk-opening');const running = el('div','bk-running');
      const topicCount = one('.mobile-toc summary>span')?.textContent;
      const marker=el('span','bk-sheet','Глава '+idx);const symbol=one('svg',current)?.cloneNode(true);
      if(symbol){symbol.setAttribute('aria-hidden','true');marker.prepend(symbol);}
      running.append(marker);
      if(topicCount){
        running.append(el('span','bk-topic-count',topicCount));
        const details=localTopics?.closest('details'),summary=details?.querySelector('summary');
        if(details && summary){
          details.id ||= 'bk-chapter-topics';
          const jump=el('a','bk-topic-jump',topicCount+' ↓');jump.href='#'+details.id;
          jump.setAttribute('aria-label','Открыть содержание главы: '+topicCount);
          jump.addEventListener('click',event=>{if(event.ctrlKey||event.metaKey||event.altKey||event.shiftKey)return;details.open=true;summary.focus({preventScroll:true});});
          running.append(jump);
        }
      }
      title.before(opening);opening.append(running,title,intro);
    }
  }
  const pop=one('#mobile-menu'),inner=one('#mobile-menu>.wrap'),toggle=one('.menu-toggle');
  if(!pop || !inner || !toggle) return;
  const original=all(':scope > a',inner);if(!original.length)return;
  const topicLinks=localTopics ? all('a[href]',localTopics) : [];
  const panel=el('div','bk-menu-panel');const heading=el('p','bk-menu-heading','Содержание');
  const pages=el('div','bk-menu-pages');pages.id='bk-menu-pages';
  const destinations=original.filter(a=>/^0[1-5]$/.test(one('.num',a)?.textContent.trim()));
  const remaining=original.filter(a=>!destinations.includes(a));
  pages.append(el('p','bk-menu-label','Справочник'),...destinations,el('p','bk-menu-label','На сайте'),...remaining);
  if(!remaining.some(a=>a.getAttribute('href')==='search.html')){
    const a=el('a','bk-index-link');a.href='search.html';a.append(el('span','num','↗'),el('span','','Указатель всех тем'));pages.append(a);
  }
  panel.append(heading);inner.replaceChildren(panel);panel.append(pages);
  if(topicLinks.length){
    const tabs=el('div','bk-menu-tabs'),topics=el('div','bk-menu-topics');topics.id='bk-menu-topics';topics.hidden=true;
    tabs.setAttribute('role','group');tabs.setAttribute('aria-label','Раздел меню');
    const buttons=[el('button','','Все главы'),el('button','','Темы главы')];
    function select(i){[pages,topics].forEach((box,k)=>{box.hidden=k!==i;buttons[k].setAttribute('aria-pressed',String(i===k));});}
    buttons.forEach((b,i)=>{b.type='button';b.setAttribute('aria-controls',i===0?pages.id:topics.id);b.addEventListener('click',()=>select(i));});
    tabs.append(...buttons);heading.after(tabs);topics.append(el('p','bk-menu-label',current?.textContent.trim() || 'В этой главе'));
    topicLinks.forEach(link=>{const a=el('a','bk-menu-topic');a.href=link.getAttribute('href');a.textContent=link.textContent;topics.append(a);});
    panel.append(topics);select(0);
    // Same page links still use the existing header's close-and-focus behavior.
    toggle.addEventListener('click',()=>{if(!pop.hidden){select(0);pop.scrollTop=0;}});
  }
  const caption=el('span','bk-menu-caption','Меню');caption.setAttribute('aria-hidden','true');toggle.append(caption);
  document.body.classList.add('bk-menu-ready');
})();
