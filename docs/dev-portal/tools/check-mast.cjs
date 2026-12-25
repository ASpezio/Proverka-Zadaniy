/* Included by check-mobile.cjs. Measure actual Cyrillic glyph runs, not just
   flex boxes: Android placed them over the topic link between 360 and 390. */
const assert=require('node:assert/strict');

function mastIssues({scale,width}){
  document.documentElement.style.fontSize=scale+'%';
  const mast=document.querySelector('.mast'), issues=[], interactions=[...mast.querySelectorAll('.brand,.topnav>a,.tools>a,.tools>button')];
  const visible=interactions.filter(x=>x.getBoundingClientRect().width>0);
  // A mobile viewport may grow scrollWidth when descendants spill. Do not
  // trust window.innerWidth as a physical right edge on a simulated phone.
  for(const el of visible){
    const r=el.getBoundingClientRect(), name=el.className || el.textContent.trim();
    if(r.left<-.75 || r.right>width+.75)issues.push(name+' outside viewport');
    if(width<=820 && (r.width<43.99||r.height<43.99))issues.push(name+' below 44px');
    if(width<=820 && el===mast.querySelector('.search-trigger') && getComputedStyle(el).clipPath!=='none')issues.push('search hidden');
    const walker=document.createTreeWalker(el,NodeFilter.SHOW_TEXT),range=document.createRange();
    while(walker.nextNode()){
      if(!walker.currentNode.textContent.trim())continue;
      range.selectNodeContents(walker.currentNode);
      for(const g of range.getClientRects()){
        if(!g.width||!g.height)continue;
        if(g.left<r.left-.75||g.right>r.right+.75)issues.push(name+' glyph extends into neighbouring control');
        for(const other of visible){
          if(other===el)continue;const b=other.getBoundingClientRect();
          if(Math.min(g.right,b.right)-Math.max(g.left,b.left)>.75 && Math.min(g.bottom,b.bottom)-Math.max(g.top,b.top)>1)
            issues.push(name+' glyph over '+(other.className||other.textContent));
        }
      }
    }
  }
  return issues;
}
module.exports=async function checkMast(browser,base,pages){
 const ctx=await browser.newContext({isMobile:true,hasTouch:true,deviceScaleFactor:2.5,reducedMotion:'reduce'}),p=await ctx.newPage();
 let checked=0;
 try{
  for(const file of pages){
    const widths=file==='journal.html' ? [...Array.from({length:201},(_,i)=>320+i),280,568,740,820,821,1024,1440] :
      [280,320,360,361,375,390,430,520,568,740,820,821,1024,1440];
    await p.goto(base+file);await p.evaluate(()=>document.fonts.ready);
    for(const width of widths){
      await p.setViewportSize({width,height:width>=568?390:812});
      for(const scale of [100,115,130,150]){
        const errors=await p.evaluate(mastIssues,{width,scale});
        assert.deepEqual(errors,[],file+' @ '+width+'px '+scale+'%');checked++;
      }
    }
  }
  await p.setViewportSize({width:375,height:812});await p.goto(base+'journal.html');
  await p.evaluate(()=>{document.documentElement.style.fontSize='130%'});
  await p.locator('.mast .search-trigger').tap();await p.locator('#find[open]').waitFor();await p.locator('#find [aria-label="Закрыть поиск"]').tap();
  const menu=p.locator('.menu-toggle');await menu.tap();assert.equal(await menu.getAttribute('aria-expanded'),'true');
  await p.locator('#mobile-menu a:visible').last().scrollIntoViewIfNeeded();
  assert.ok(await p.locator('#mobile-menu').evaluate(e=>e.getBoundingClientRect().bottom<=visualViewport.height+1));
  await menu.tap();assert.equal(await menu.getAttribute('aria-expanded'),'false');
  await p.locator('.mast .theme-toggle').tap();assert.equal(await p.locator('html').getAttribute('data-theme'),'dark');
  await p.locator('.mast-index-link').tap();await p.waitForURL('**/search.html');
  console.log(checked+' scaled masthead layouts, topic/search/theme/menu touch targets OK');
 }finally{await ctx.close()}
};
