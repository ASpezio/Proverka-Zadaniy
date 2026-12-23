/* Run after build.py; requires Playwright/Chromium. Only serves the built public portal. */
const assert=require('node:assert/strict'),http=require('node:http'),path=require('node:path');
const fs=require('node:fs'),{once}=require('node:events'),{chromium}=require('playwright');
const base=path.resolve(__dirname,'../site');
const server=http.createServer((req,res)=>{
  const file=path.resolve(base,'.'+new URL(req.url,'http://localhost').pathname);
  if(!file.startsWith(base+path.sep)||!fs.existsSync(file)||!fs.statSync(file).isFile()){res.writeHead(404);res.end();return;}
  const mime={'.html':'text/html;charset=utf-8','.js':'application/javascript','.css':'text/css','.svg':'image/svg+xml','.png':'image/png','.woff2':'font/woff2'};
  res.setHeader('content-type',mime[path.extname(file)]||'application/octet-stream');fs.createReadStream(file).pipe(res);
});
async function check(browser,width){
  const page=await browser.newPage({viewport:{width,height:width===390?844:960},reducedMotion:'no-preference'});
  const errors=[];page.on('pageerror',e=>errors.push(String(e)));
  const url='http://127.0.0.1:'+server.address().port+'/';
  await page.clock.install();
  const wait=async n=>{await page.clock.fastForward(n);await new Promise(r=>setTimeout(r,70));};
  const move=async el=>{for(let i=0;i<2;i++){await el.evaluate(n=>n.scrollIntoView({block:'center',behavior:'instant'}));await wait(180);}};
  const state=f=>f.locator('.md-transport').getAttribute('data-state');
  const id=f=>f.locator('[role=tab][aria-selected=true]').getAttribute('id');
  const activeCount=()=>page.locator('.md-transport[data-state=playing]').count();
  const stages=page.locator('figure.micro-diagram,section.review-proof');
  const checked=[];
  for(const [chapter,count] of Object.entries({start:1,architecture:1,journal:1,platform:1,checking:8})){
    await page.goto(url+chapter+'.html');await page.locator('.md-projector').first().waitFor({state:'attached'});
    await page.evaluate(()=>document.fonts.ready);if(await stages.count()!==count)console.log(width,chapter,await stages.evaluateAll(ns=>ns.map(n=>[n.id,n.className,n.parentElement?.className,n.getRootNode()?.host?.className,n.outerHTML.slice(0,120)])));assert.equal(await stages.count(),count);
    for(const f of await stages.all()){
      await move(f);
      await f.locator('.md-transport[data-state=playing]').waitFor({state:'attached',timeout:4500});
      assert.equal(await state(f),'playing',chapter+' visible diagram');
      const tabs=f.locator('[role=tab]'),length=await tabs.count();
      const rail=f.locator('.md-time');assert.equal(await rail.count(),1);assert.ok((await rail.boundingBox()).height>=2);
      for(let i=0;i<length;i++){
        assert.equal(await activeCount(),1);
        assert.equal(await id(f),await tabs.nth(i).getAttribute('id'),chapter+' stage '+i);
        const shown=f.locator('[role=tabpanel]:not([hidden])');
        assert.equal(await shown.count(),1);
        assert.equal(await shown.getAttribute('id'),await tabs.nth(i).getAttribute('aria-controls'));
        await wait(12000);
      }
      assert.equal(await id(f),await tabs.first().getAttribute('id'),chapter+' loop');
      checked.push(await f.getAttribute('id')||'спорная цитата');
    }
  }
  const f=stages.first(),btn=f.locator('.md-projector'),tabs=f.locator('[role=tab]');
  await move(f);await tabs.nth(1).click();await tabs.nth(1).press('End');
  const last=await tabs.last().getAttribute('id');
  assert.equal(await id(f),last);assert.equal(await state(f),'paused');
  await move(stages.last());await wait(12000);await move(f);await wait(12000);
  assert.equal(await id(f),last);assert.equal(await state(f),'paused');
  await btn.click();await move(f);await wait(12000);assert.equal(await id(f),await tabs.first().getAttribute('id'));
  await btn.click();assert.equal(await state(f),'paused');await wait(12000);assert.equal(await id(f),await tabs.first().getAttribute('id'));
  await btn.click();await move(stages.last());const held=await id(f);await wait(12000);assert.equal(await id(f),held);
  await move(f);assert.equal(await state(f),'playing');await wait(12000);assert.notEqual(await id(f),held);
  await f.locator('.figure-btn').click();await page.locator('#figure-view[open]').waitFor();
  assert.equal(await activeCount(),0);await page.keyboard.press('Escape');await move(f);await wait(12000);
  assert.equal(await state(f),'paused');
  await page.emulateMedia({reducedMotion:'reduce'});await wait(500);await move(stages.last());const g=stages.last();
  const frame=await id(g);await wait(12000);assert.equal(await activeCount(),0);assert.equal(await id(g),frame);assert.ok(await g.locator('.md-time').isHidden());
  await g.getByRole('button',{name:'Следующий фрагмент'}).click();assert.notEqual(await id(g),frame);
  await page.emulateMedia({reducedMotion:'no-preference'});await move(f);await btn.click();await move(f);
  assert.equal(await state(f),'playing');
  // Simulate the document state that Chromium sets on background tabs.
  await page.evaluate(()=>{Object.defineProperty(document,'hidden',{value:true,configurable:true});document.dispatchEvent(new Event('visibilitychange'));});
  const hiddenStep=await id(f);await wait(12000);assert.equal(await activeCount(),0);assert.equal(await id(f),hiddenStep);
  await page.evaluate(()=>{delete document.hidden;document.dispatchEvent(new Event('visibilitychange'));});
  assert.equal(await state(f),'playing');await wait(12000);assert.notEqual(await id(f),hiddenStep);
  const actual=await browser.newPage({viewport:{width,height:width===390?844:960},reducedMotion:'no-preference'});
  await actual.goto(url+'checking.html');await actual.evaluate(()=>document.fonts.ready);
  const scene=actual.locator('#workshop-moodle'),ctl=scene.locator('.md-projector'),choices=scene.locator('[role=tab]');
  const center=el=>el.evaluate(n=>n.scrollIntoView({block:'center',behavior:'instant'}));
  await center(scene);await choices.first().click();await ctl.click();
  const line=scene.locator('.md-time'),value=()=>line.evaluate(n=>n.firstElementChild.getBoundingClientRect().width/n.getBoundingClientRect().width);
  const duration=await scene.locator('[role=tabpanel]:not([hidden])').evaluate(n=>Math.max(5200,Math.min(11000,2600+n.textContent.trim().split(/\s+/).length*100)));
  const size=await scene.locator('.md-transport').boundingBox();
  assert.ok(await value()<.2,'new interval starts empty');
  await actual.waitForTimeout(duration*.35);const mid=await value();assert.ok(mid>.26&&mid<.75,'painted fraction: '+mid);
  await ctl.click();await actual.waitForTimeout(100);const frozen=await value();await actual.waitForTimeout(350);
  assert.ok(Math.abs((await value())-frozen)<.008,'pause freezes painted width');
  await ctl.click();await actual.waitForTimeout(290);assert.ok(await value()>frozen,'resume keeps elapsed progress');
  await center(actual.locator('h1'));await actual.waitForTimeout(110);const off=await value();await actual.waitForTimeout(300);
  assert.ok(Math.abs((await value())-off)<.008,'offscreen freezes painted width');
  await center(scene);await actual.waitForTimeout(70);const resumed=await value();assert.ok(resumed>=off-.01&&resumed<1);
  await actual.waitForTimeout(Math.ceil((1-resumed)*duration)+220);
  assert.equal(await choices.nth(1).getAttribute('aria-selected'),'true');assert.ok(await value()<.22,'line resets at next caption');
  const after=await scene.locator('.md-transport').boundingBox();assert.equal(after.height,size.height);assert.equal(after.width,size.width);
  await actual.close();
  assert.deepEqual(errors,[]);
  console.log(width+'px: '+checked.length+' walkthroughs, every stage and wraparound; manual hold, keyboard, explicit restart, visible only, modal, reduced motion, visibility events and timed progress (start / middle / pause / next) OK.');
  await page.close();
}
(async()=>{server.listen(0,'127.0.0.1');await once(server,'listening');let browser;
  try{browser=await chromium.launch();await Promise.all([390,1440].map(w=>check(browser,w)));}
  finally{await browser?.close();server.close();}
})().catch(err=>{console.error(err);process.exitCode=1;});
