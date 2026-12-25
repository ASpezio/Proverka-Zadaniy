/* Exercise the built Pages artifact, including its real URL prefix and 404 <base>.
   A page can fit the viewport while two labels overlap or a table column is 17px wide. */
const assert = require('node:assert/strict');
const fs = require('node:fs');
const http = require('node:http');
const path = require('node:path');
const {once} = require('node:events');
const {chromium} = require('playwright');

const dir = path.resolve(__dirname, '../site');
const prefix = '/Proverka-Zadaniy/';
const mime = {'.html':'text/html;charset=utf-8','.css':'text/css','.js':'application/javascript',
  '.svg':'image/svg+xml','.png':'image/png','.webp':'image/webp','.woff':'font/woff',
  '.woff2':'font/woff2','.webm':'video/webm','.json':'application/json','.gif':'image/gif'};
const server = http.createServer((req, res) => {
  const name = decodeURIComponent(new URL(req.url,'http://localhost').pathname);
  const file = path.resolve(dir, name === prefix ? 'index.html' : name.slice(prefix.length));
  if (!name.startsWith(prefix) || !file.startsWith(dir+path.sep) ||
      !fs.existsSync(file) || !fs.statSync(file).isFile()) {
    res.writeHead(404); res.end(); return;
  }
  res.setHeader('content-type', mime[path.extname(file)] || 'application/octet-stream');
  fs.createReadStream(file).pipe(res);
});

// This code runs in the browser so wrapping is measured after the actual Cyrillic fonts load.
function layoutIssues() {
  const issues = [];
  if (document.documentElement.scrollWidth > document.documentElement.clientWidth+1)
    issues.push('horizontal page overflow');
  const range = document.createRange();
  function textBounds(el) {
    range.selectNodeContents(el);
    return [...range.getClientRects()].filter(r=>r.width>1 && r.height>1);
  }
  const brand = document.querySelector('.mast .brand strong'), index = document.querySelector('.mast-index-link');
  if (brand && index) {
    const link = index.getBoundingClientRect();
    for (const r of textBounds(brand)) {
      if (Math.min(link.right,r.right)-Math.max(link.left,r.left)>1 &&
          Math.min(link.bottom,r.bottom)-Math.max(link.top,r.top)>2)
        issues.push('brand overlaps subject index');
    }
  }
  // Detect lettering overflowing its own control, not just the page boundary.
  for (const btn of document.querySelectorAll('.ex-control button,.trace-node,.spatial-tabs button,.journey-node,.mast-index-link')) {
    if (!btn.checkVisibility() || !btn.getBoundingClientRect().width) continue;
    const b = btn.getBoundingClientRect(), walker = document.createTreeWalker(btn, NodeFilter.SHOW_TEXT);
    while(walker.nextNode()) {
      if (!walker.currentNode.textContent.trim()) continue;
      for(const r of textBounds(walker.currentNode)) {
        if(r.left<b.left-2 || r.right>b.right+2 || r.top<b.top-3 || r.bottom>b.bottom+3)
          issues.push('text outside control: '+walker.currentNode.textContent.trim());
      }
    }
  }
  for(const table of document.querySelectorAll('.prose table')) {
    for(const cell of table.querySelectorAll('tbody td,tbody th')){
      if(!cell.textContent.trim() || !cell.checkVisibility() || !cell.offsetWidth) continue;
      if(cell.closest('details:not([open])')) continue; // exercised explicitly below
      const style=getComputedStyle(cell);
      const contentWidth=cell.clientWidth-parseFloat(style.paddingLeft)-parseFloat(style.paddingRight);
      if(contentWidth < 60 && cell.textContent.trim().length>4)
        issues.push('narrow column ('+Math.round(contentWidth)+'px): '+cell.textContent.trim().slice(0,55));
    }
    if(innerWidth<=680 && table.classList.contains('entry-table')) {
      for(const row of table.tBodies[0].rows) {
        const labels=[...row.cells].map(c=>c.querySelector('.entry-label')?.textContent);
        const headers=[...table.tHead.rows[0].cells].map(c=>c.textContent.trim().replace(/\s+/g,' '));
        if(labels.some((s,i)=>s!==headers[i]) || labels.length!==headers.length)
          issues.push('wrong column name on phone');
      }
    }
  }
  return [...new Set(issues)];
}

async function testPhoneControls(page) {
  const menu=page.locator('.mast .menu-toggle');
  await menu.tap(); assert.equal(await menu.getAttribute('aria-expanded'),'true');
  await menu.tap(); assert.equal(await menu.getAttribute('aria-expanded'),'false');
  for(const n of [2,0,1]) {
    const button=page.locator('[data-spatial="'+n+'"]');
    await button.tap(); assert.equal(await button.getAttribute('aria-pressed'),'true');
    assert.equal(await page.locator('.spatial-enlarge').getAttribute('href'),
      'assets/media/'+['tasks','check','journal'][n]+'.png');
  }
  for(const n of [0,1,2,3]) {
    const layer=page.locator('.ex-control [data-target="'+n+'"]');
    await layer.tap(); assert.equal(await layer.getAttribute('aria-pressed'),'true');
    const station=page.locator('.trace-node[data-node="'+(n+1)+'"]');
    await station.tap(); assert.equal(await station.getAttribute('aria-current'),'step');
    assert.deepEqual(await page.evaluate(layoutIssues),[]);
  }
  assert.ok(await page.locator('.packet-protocols').isVisible());
}

(async()=>{
  server.listen(0,'127.0.0.1'); await once(server,'listening');
  const b=await chromium.launch(process.env.PV_CHROMIUM?{executablePath:process.env.PV_CHROMIUM}:{});
  try{
    const url='http://127.0.0.1:'+server.address().port+prefix;
    const pages=fs.readdirSync(dir).filter(n=>n.endsWith('.html')).sort();
    let count=0;
    for(const width of [320,360,390,430,768,1440]){
      const ctx=await b.newContext({viewport:{width,height:844},hasTouch:width<800,isMobile:width<800,deviceScaleFactor:1,reducedMotion:'reduce'});
      for(const file of pages){
        const page=await ctx.newPage(),errors=[];
        page.on('pageerror',e=>errors.push(String(e)));
        await page.goto(url+file); await page.evaluate(()=>document.fonts.ready);
        // Hidden source tables become visible via the same native disclosure a reader can open.
        await page.evaluate(()=>document.querySelectorAll('details').forEach(e=>{
          if(e.querySelector('table')) e.open=true;
        }));
        for(const theme of ['light','dark']){
          await page.evaluate(t=>{document.documentElement.dataset.theme=t},theme);
          assert.equal(await page.evaluate(()=>document.documentElement.clientWidth),width);
          assert.deepEqual(await page.evaluate(layoutIssues),[],file+' @ '+width+' '+theme);
          if(file==='index.html' && [320,390].includes(width)) await testPhoneControls(page);
          if(file==='journal.html' && width<=430){
            const reached=await page.locator('.matrix-scroll').evaluateAll(nodes=>nodes.map(el=>{
              el.scrollLeft=el.scrollWidth;
              const last=el.querySelector('thead tr').lastElementChild.getBoundingClientRect(),box=el.getBoundingClientRect();
              const ok=el.scrollLeft>0 && last.right<=box.right+1 && last.left>=box.left-1;
              el.scrollLeft=0; return ok;
            }));
            assert.ok(reached.length && reached.every(Boolean),'last numeric column unreachable');
          }
          ++count;
        }
        assert.deepEqual(errors,[]); await page.close();
      }
      await ctx.close(); console.log(width+'px: all pages/light/dark OK');
    }
    console.log(count+' responsive page checks passed');
    await require('./check-mast.cjs')(b,url,pages);
    await require('./check-raster.cjs')(b,url,pages);
  }finally{await b.close();server.close()}
})().catch(e=>{console.error(e);process.exitCode=1});
