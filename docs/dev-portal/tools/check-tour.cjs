const assert=require("node:assert/strict"),path=require('node:path'),fs=require('node:fs'),http=require('node:http'),{once}=require('node:events');
// Run python docs/dev-portal/build.py first, then node docs/dev-portal/tools/check-tour.cjs.
const {chromium}=require("playwright");const check=true,base=path.join(__dirname,"..","site");
async function capturePanel(p,sel,file){
 const first=p.locator(sel),frame=p.locator('.native-viewport');
 await first.evaluate(n=>window.scrollTo({top:n.getBoundingClientRect().top+scrollY-84,behavior:'instant'}));
 const a=await first.boundingBox(),v=await frame.boundingBox();
 await p.screenshot({path:file,clip:{x:v.x,y:a.y,width:v.width,height:Math.min(v.y+v.height,p.viewportSize().height)-a.y},animations:'disabled'});
}
(async()=>{const server=http.createServer((req,res)=>{const u=new URL(req.url,'http://localhost'),f=path.join(base,u.pathname==='/'?'index.html':decodeURIComponent(u.pathname));if(!f.startsWith(base+'/')||!fs.existsSync(f)){res.statusCode=404;return res.end();}res.setHeader('content-type',({'.html':'text/html;charset=utf-8','.css':'text/css','.js':'application/javascript','.png':'image/png','.woff2':'font/woff2'})[path.extname(f)]||'application/octet-stream');fs.createReadStream(f).pipe(res);});server.listen(0,'127.0.0.1');await once(server,"listening");const b=await chromium.launch();try{const results={};for(const width of (check?[320,390,768,1024,1440]:[390,1440])){const p=await b.newPage({viewport:{width,height:width>500?960:844},reducedMotion:'reduce'});await p.goto('http://127.0.0.1:'+server.address().port,{waitUntil:"domcontentloaded"});await p.locator('[data-native-controls]').waitFor();await p.locator('#demo').scrollIntoViewIfNeeded();const sg=p.locator('[data-shot-select]'),keys=await sg.locator('option').evaluateAll(ns=>ns.map(n=>n.value));const measures={};
for(const id of keys){await sg.evaluate((el,key)=>{el.value=key;el.dispatchEvent(new Event('change'));},id);const shot=p.locator('.native-viewport [data-shot-image]');await shot.evaluate(el=>el.decode());const m=await shot.evaluate(el=>{let r=el.getBoundingClientRect(),v=el.closest('.native-viewport').getBoundingClientRect(),s=el.closest('.native-scroll');return {top:Math.round(v.top-el.closest("#demo").getBoundingClientRect().top),viewport:[v.width,v.height].map(Math.round),img:[r.width,r.height].map(Math.round),native:[el.naturalWidth,el.naturalHeight],range:s?Math.max(0,s.scrollHeight-s.clientHeight):null,pageOverflow:document.documentElement.scrollWidth>innerWidth};});measures[id]=m;
if(check){assert.ok(m.img[0]<=m.native[0]+1,id+' scaled beyond native');assert.ok(Math.abs(m.img[1]-m.img[0]*m.native[1]/m.native[0])<2.1,id+' distorted');assert.ok(!m.pageOverflow,id+' overflow');assert.deepEqual(m.viewport,measures[keys[0]].viewport);}
}
if(check){
 assert.ok(keys.includes('look')&&keys.includes('settings'));assert.equal(keys.length,19);
 assert.ok(Math.abs(measures.check.img[0]-measures.report.img[0])<=1);
 assert.ok(measures.report.range>0);
 const viewport=p.locator('.native-viewport'), board=viewport.locator('[data-shot-board]');
 await sg.selectOption("report");await viewport.locator('[data-shot-to="settings"]').click();await board.locator('[data-shot-to="report"]').waitFor();assert.equal(await sg.inputValue(),"settings");await board.locator('[data-shot-to="report"]').click();assert.equal(await sg.inputValue(),"report");await board.locator('[data-shot-to="look"]').click();assert.equal(await sg.inputValue(),"look");await board.locator('[data-shot-to="report"]').click();assert.equal(await sg.inputValue(),"report");
 const sc=p.locator('.native-scroll');await sc.evaluate(el=>el.scrollTop=el.scrollHeight);assert.ok(await sc.evaluate(el=>el.scrollTop>0));await sg.selectOption('check');assert.equal(await sc.evaluate(el=>el.scrollTop),0);assert.equal(await p.locator('[data-shot-play]').getAttribute("aria-pressed"),"false");
 await sg.selectOption('report');await p.locator('[data-fit-sheet]').click();assert.equal(await sc.evaluate(el=>el.scrollHeight-el.clientHeight),0);await p.locator('[data-fit-sheet]').click();assert.ok(await sc.evaluate(el=>el.scrollHeight-el.clientHeight>0));
 await p.locator('[data-enlarge]').click();await p.locator('dialog[open] [data-shot-image]').evaluate(e=>e.decode());assert.ok(await p.locator('dialog[open] [data-shot-image]').evaluate(e=>Math.abs(e.getBoundingClientRect().width-e.naturalWidth)<1));await p.keyboard.press('Escape');
 if(width===390||width===1440){
  // The actual × in the subject drawer returns to its opener, including in
  // the enlarged photograph. An ordinary 44px button is also available on phones.
  await sg.selectOption('tasks');await board.locator('[data-shot-to=subject-checks]').click();
  await board.locator('[aria-label^="Закрыть предметные проверки"]').click();assert.equal(await sg.inputValue(),'tasks');
  await sg.selectOption('journal');await sg.selectOption('subject-checks');await p.locator('[data-close-subject]').click();assert.equal(await sg.inputValue(),'journal');
  await sg.selectOption('subject-checks');await p.locator('[data-close-subject]').focus();await p.keyboard.press('Escape');assert.equal(await sg.inputValue(),'journal');
  await sg.selectOption('tasks');await sg.selectOption('subject-checks');await p.locator('[data-enlarge]').click();
  await p.locator('dialog[open] [aria-label^="Закрыть предметные проверки"]').click();assert.equal(await sg.inputValue(),'tasks');
  await p.keyboard.press('Escape');
  // Every theme is a genuine capture of the same journal, not a browser tint.
  const style=p.locator('[data-style-select]'),section=p.locator('[data-settings-select]');
  await p.locator('[data-shot-shortcut=look]').click();
  const ids=await style.locator('option').evaluateAll(ns=>ns.map(n=>n.value).filter(Boolean));assert.equal(ids.length,13);
  for(const key of ids){
   await style.selectOption(key);const img=board.locator('img');await img.evaluate(e=>e.decode());
   assert.equal(await img.evaluate(e=>e.naturalWidth),1180);assert.ok((await img.getAttribute('src')).endsWith('/style-'+key+'.webp'));
   assert.equal(await p.locator('#demo [data-shot-original]').first().getAttribute('href'),await img.getAttribute('src'));
  }
  await style.selectOption('');await board.locator('[data-shot-to="style:news"]').click();
  assert.equal(await style.inputValue(),'news');assert.equal(await p.locator('[data-shot-play]').getAttribute('aria-pressed'),'false');
  if(process.env.TOUR_SHOTS){
   fs.mkdirSync(process.env.TOUR_SHOTS,{recursive:true});
   await capturePanel(p,'[data-style-explore]',path.join(process.env.TOUR_SHOTS,'styles-'+width+'.png'));
  }
  await style.selectOption('');await p.locator('[data-shot-shortcut=settings]').click();await board.locator('img').evaluate(e=>e.decode());
  assert.equal(await section.locator('option').count(),15);assert.ok(await sc.evaluate(el=>el.scrollHeight>el.clientHeight*4));
  await section.selectOption('11');assert.ok(await sc.evaluate(el=>el.scrollTop>0));
  await sc.evaluate(el=>el.scrollTop=el.scrollHeight);assert.ok(await sc.evaluate(el=>Math.abs(el.scrollHeight-el.scrollTop-el.clientHeight)<2));
  await p.locator('[data-enlarge]').click();assert.ok(await p.locator('.native-zoomport').evaluate(el=>el.scrollTop>0));await p.keyboard.press('Escape');
  if(process.env.TOUR_SHOTS){
    await section.selectOption('13');await capturePanel(p,'[data-settings-explore]',path.join(process.env.TOUR_SHOTS,'settings-'+width+'.png'));
  }
  await sg.selectOption('check');
  // Exercise an actual motion cycle; controls are above the screen on the phone.
  // Change while the photograph is on screen, then use the real controls below.
  await p.emulateMedia({reducedMotion:"no-preference"});await viewport.scrollIntoViewIfNeeded();
  await p.evaluate(()=>{window.tourTransitions=0;new MutationObserver(ns=>ns.forEach(n=>n.addedNodes.forEach(el=>{if(el.classList?.contains("native-transition"))window.tourTransitions++;}))).observe(document.querySelector(".native-viewport"),{childList:true});const list=document.querySelector("[data-shot-select]");list.value="look";list.dispatchEvent(new Event("change"));});
  await board.locator('[data-shot-image]').evaluate(e=>e.decode());await p.waitForTimeout(480);assert.ok(await p.evaluate(()=>window.tourTransitions>0&&!document.querySelector(".native-transition")));
  await p.locator('[data-shot-play]').click();await p.waitForTimeout(850);
  const clock=()=>p.evaluate(()=>{const active=document.querySelector('[data-thumb][aria-current=true] .shot-time-fill'),rail=document.querySelector('[data-film-progress]');return [active,rail].map(e=>({phase:new DOMMatrixReadOnly(getComputedStyle(e).transform).a,h:e.getBoundingClientRect().height}));});
  const first=await clock();assert.equal(await sg.inputValue(),"look");assert.ok(first[0].phase>.02&&first[0].phase<1&&first.every(e=>e.h>=3));assert.ok(Math.abs(first[0].phase-first[1].phase)<.012);
  for(let n=0;n<150&&await sg.inputValue()!=='settings';n++)await p.waitForTimeout(50);assert.equal(await sg.inputValue(),'settings');
  assert.ok((await clock())[0].phase<.2);

  await p.locator('[data-shot-shortcut=look]').click();assert.equal(await sg.inputValue(),"look");assert.equal(await p.locator('[data-shot-play]').getAttribute("aria-pressed"),"false");await p.waitForTimeout(4800);assert.equal(await sg.inputValue(),"look");
  await p.emulateMedia({reducedMotion:"reduce"});await p.locator('[data-shot-shortcut=settings]').click();assert.equal(await sg.inputValue(),"settings");assert.equal(await viewport.locator('.native-transition').count(),0);assert.ok((await clock()).every(el=>el.phase===0));
  if(process.env.TOUR_SHOTS){fs.mkdirSync(process.env.TOUR_SHOTS,{recursive:true});await sg.selectOption("report");await viewport.screenshot({path:path.join(process.env.TOUR_SHOTS,"report-"+width+".png")});await p.locator("#demo").screenshot({path:path.join(process.env.TOUR_SHOTS,"tour-"+width+".png")});}
}
} results[width]={steps:keys.length,check:measures.check,report:measures.report,settings:measures.settings};await p.close();}console.log(JSON.stringify(results,null,2));}finally{await b.close();server.close();}})().catch(e=>{console.error(e);process.exitCode=1;});
