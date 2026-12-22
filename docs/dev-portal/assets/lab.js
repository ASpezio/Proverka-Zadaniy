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
