const assert=require('node:assert/strict'),http=require('node:http'), fs=require('node:fs'),path=require('node:path');
const { chromium }=require('playwright');
const root=path.resolve(__dirname,'../site');
const types={'.html':'text/html; charset=utf-8','.js':'application/javascript','.css':'text/css','.png':'image/png','.webp':'image/webp','.jpg':'image/jpeg','.svg':'image/svg+xml','.woff2':'font/woff2','.gif':'image/gif','.mp4':'video/mp4'};
(async()=>{
const server=http.createServer((req,res)=>{const u=new URL(req.url,'http://127.0.0.1'), f=path.resolve(root,'.'+decodeURIComponent(u.pathname==='/'?'/index.html':u.pathname)); if(!f.startsWith(root+'/')||!fs.existsSync(f)){res.writeHead(404);res.end();return;}res.setHeader('content-type',types[path.extname(f)]||'application/octet-stream');fs.createReadStream(f).pipe(res);});
await new Promise(r=>server.listen(0,'127.0.0.1',r));const base='http://127.0.0.1:'+server.address().port;
const browser=await chromium.launch();
try {for(const [width,height] of [[320,680],[390,844],[1440,900]]){
 const touch=width<500; const ctx=await browser.newContext({viewport:{width,height},reducedMotion:'reduce',isMobile:touch,hasTouch:touch});
 const p=await ctx.newPage();p.setDefaultTimeout(7500);let errors=[],pop=[];
 p.on('pageerror',e=>errors.push(String(e)));p.on('console',m=>{if(m.type()==='error')errors.push(m.text())});ctx.on('page',a=>pop.push(a));
 await p.goto(base,{waitUntil:'domcontentloaded'});
 const box=p.locator('#shot-glass'),stage=box.locator('.sg-stage');
 const open=async sel=>{
   const a=p.locator(sel).filter({visible:true}).first();
   // 1.47 doesn't support Locator.filter({visible}); :visible marker is on individual selectors, not here.
   const href=await a.getAttribute('href');
   if(touch){await a.tap()} else {await a.focus();await p.keyboard.press('Enter')}
   await box.waitFor({state:'visible'});await box.locator('img').evaluate(i=>i.decode());
   assert.equal(await box.locator('img').evaluate(i=>i.src), new URL(href,p.url()).href);
   const fit=box.locator('.sg-fit'),native=box.locator('.sg-pixels');assert.equal(await fit.getAttribute('aria-pressed'),'true');
   assert.equal(await box.locator('.sg-close').evaluate(a=>document.activeElement===a),true);
   assert.ok(await p.evaluate(()=>document.documentElement.scrollWidth <= innerWidth+1),'page overflow');
   let size=await stage.evaluate(e=>[e.scrollWidth,e.clientWidth,e.scrollHeight,e.clientHeight]);
   assert.ok(size[0]<=size[1]+1&&size[2]<=size[3]+1,'fit overflow '+size);
   await native.click();size=await box.locator('img').evaluate(e=>[e.clientWidth,e.naturalWidth]);
   assert.equal(size[0],size[1]);await stage.evaluate(e=>{e.scrollLeft=40;e.scrollTop=25});
   assert.equal(await p.evaluate(()=>document.documentElement.scrollLeft),0);assert.equal(await box.locator('.sg-original').getAttribute('target'),'_blank');
   await fit.click();assert.equal(await stage.evaluate(e=>e.scrollLeft),0);
   return a;
 };
 let a=await open('.spatial-enlarge:visible');await p.keyboard.press('Escape');await box.waitFor({state:'hidden'});assert.equal(await a.evaluate(e=>document.activeElement===e),true);
 a=await open('.ex-origin:visible');await box.locator('.sg-close').click();await box.waitFor({state:'hidden'});
 await p.locator('.ex-control [data-target="3"]').click();a=await open('.ex-origin:visible');assert.ok((await box.locator('img').getAttribute('src')).endsWith('report-teacher.png'));await box.locator('.sg-close').click();
 a=await open('.journey-context-panel:not([hidden]) .journey-context-photo:visible');await p.mouse.click(1,1);await box.waitFor({state:'hidden'});
 a=await open('.story-scene:not([hidden]) .detail-crop:visible');await box.locator('.sg-close').click();
 a=await open('.story-screen .sg-hit:visible');await box.locator('.sg-close').click();
 // The underlying proof layer selector still changes state rather than becoming an image activator.
 const tab=p.locator('.ex-control [data-target="2"]');await tab.click();assert.equal(await tab.getAttribute('aria-pressed'),'true');assert.equal(await box.isVisible(),false);
 const nativeButton=p.locator('[data-enlarge]:visible').first();await nativeButton.click();assert.equal(await p.locator('[data-shot-dialog]').isVisible(),true);assert.equal(await box.isVisible(),false);await p.keyboard.press('Escape');
 await p.goto(base+'/checking.html',{waitUntil:'domcontentloaded'});
 let chapter=p.locator('a.specimen-open:visible').first();await chapter.click();await p.locator('.chapter-glass[open]').waitFor();assert.equal(await box.isVisible(),false);await p.keyboard.press('Escape');
 a=await open('a[href$="open-ods.png"]:visible');let raw=box.locator('.sg-original'),pic=await box.locator('img').getAttribute('src');assert.equal(pop.length,0);
 const [view]=await Promise.all([ctx.waitForEvent('page'), raw.click()]);await view.waitForLoadState('domcontentloaded');assert.equal(view.url(),pic);await view.close();await box.locator('.sg-close').click();
 assert.deepEqual(errors,[]);await ctx.close();console.log(width+'px: touch/keyboard/full image/fit+1:1/Escape/button/outside/focus/no overflow; original only on request, chapter/simulator preserved.');
}}finally{await browser.close();await new Promise(r=>server.close(r))}
})().catch(err=>{console.error(err);process.exitCode=1;});
