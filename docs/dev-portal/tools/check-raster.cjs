/* Included by check-mobile.cjs. The published originals, chapter crops and
   actual switchable documentation photos have different layout contracts. */
const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path');
module.exports=async function checkRaster(browser,base,pages){
 const media=fs.readdirSync(path.resolve(__dirname,'../site/assets/media')).filter(n=>/\.(?:png|webp|gif|webm)$/.test(n)).sort();
 let states=0,placements=0;
 for(const width of [375,1440]){
  const touch=width<500,ctx=await browser.newContext({viewport:{width,height:touch?812:900},isMobile:touch,hasTouch:touch,reducedMotion:'reduce'}),p=await ctx.newPage();
  const use=el=>touch?el.tap():el.click();
  p.setDefaultTimeout(7500);
  try{
   await p.goto(base+'index.html');
   if(touch){
    for(const n of media){
     const ok=await p.evaluate(async url=>{
      if(!url.endsWith('.webm')){const i=new Image();i.src=url;await i.decode();return i.naturalWidth>0&&i.naturalHeight>0}
      const v=document.createElement('video');v.preload='metadata';v.muted=true;
      try{await new Promise((ok,no)=>{v.onloadedmetadata=ok;v.onerror=no;v.src=url});return v.videoWidth>0&&v.videoHeight>0&&v.duration>0}
      finally{v.removeAttribute('src');v.load()}
     },base+'assets/media/'+n);assert.ok(ok,n);
    }
   }
   if(touch)console.log(media.length+' original raster and video files decoded');
   for(const file of pages){
    await p.goto(base+file);await p.evaluate(()=>document.fonts.ready);
    for(const theme of ['light','dark']){
     await p.evaluate(t=>{document.documentElement.dataset.theme=t},theme);
     // Disclosures in the format matrix contain real images too.
     await p.evaluate(()=>document.querySelectorAll('details').forEach(d=>{if(d.querySelector('img'))d.open=true}));
     const findings=await p.evaluate(async()=>{
      let failures=[],count=0;
      for(const img of document.images){
       if(!/\.(png|webp|gif)(?:$|\?)/i.test(img.src))continue;
       img.loading='eager';await img.decode();
       if(!img.checkVisibility({visibilityProperty:true}))continue;
       const r=img.getBoundingClientRect();if(!r.width||!r.height)continue;++count;
       // Projected windows can have a non-rectangular transform, contained
       // images may sit inside a deliberately fixed preview frame.
       if(img.matches('.prose :is(p,td)>a>img')){
         const a=img.parentElement.getBoundingClientRect();
         if(r.top<a.top-1||r.bottom>a.bottom+1||r.left<a.left-1||r.right>a.right+1)failures.push(img.src+' focus ring does not enclose photograph');
       }
       if(img.closest('.spatial-scene')||getComputedStyle(img).objectFit!=='fill')continue;
       if(Math.abs(r.height-r.width*img.naturalHeight/img.naturalWidth)>2.1)failures.push(img.src+' distorted');
       if(r.width>img.naturalWidth+2 && img.closest('.chat-doc-shot,.specimen'))failures.push(img.src+' raster upscaled');
      }
      return {failures,count}
     });
     placements+=findings.count;assert.deepEqual(findings.failures,[],file+' @ '+width+' '+theme);
     for(const a of await p.locator('a.specimen-open').all()){
      const crop=await a.locator('.specimen-crop').count(),href=await a.getAttribute('href');
      await use(a);const box=p.locator('.chapter-glass[open]'),img=box.locator('.cg-sheet img');
      await img.evaluate(i=>i.decode());assert.equal(await img.evaluate(i=>i.src),new URL(href,p.url()).href);
      assert.equal(await box.locator('.cg-region').count(),crop?1:0,'wrong crop key for '+href);
      const within=await box.locator('.cg-scroll').evaluate(s=>s.scrollWidth<=s.clientWidth+1&&s.scrollHeight<=s.clientHeight+1);
      assert.ok(within,'fit-mode scrollbars '+href);
      await use(box.locator('.cg-zoom'));assert.equal(await img.evaluate(i=>i.clientWidth),await img.evaluate(i=>i.naturalWidth));
      await use(box.locator('.cg-close'));assert.equal(await a.evaluate(el=>document.activeElement===el),true);
      ++states;
     }
     if(file!=='index.html')continue;
     // Pick every capture (including hidden tabs) using its real selector.
     const tour=p.locator('[data-shot-select]'), pic=p.locator('.native-viewport [data-shot-image]');
     for(const item of await tour.locator('option').evaluateAll(os=>os.map(o=>o.value))){
      await tour.selectOption(item);await pic.evaluate(i=>i.decode());
      assert.ok(await pic.evaluate(i=>Math.abs(i.clientHeight-i.clientWidth*i.naturalHeight/i.naturalWidth)<=2 && i.clientWidth<=i.naturalWidth+1));++states;
     }
     await tour.selectOption('look');
     const styles=p.locator('[data-style-select]');
     for(const id of await styles.locator('option').evaluateAll(os=>os.map(o=>o.value).filter(Boolean))){
      await styles.selectOption(id);await pic.evaluate(i=>i.decode());assert.ok((await pic.getAttribute('src')).endsWith('/style-'+id+'.webp'));++states;
     }
     for(const tab of await p.locator('.ex-control [data-target]').all()){
      await use(tab);
      const delta=await p.locator('.ex-origin .ex-crop').evaluate(e=>{
       const i=e.querySelector('img'),bb=e.getBoundingClientRect(),r=i.getBoundingClientRect(),s=getComputedStyle(e);
       const W=Number(s.getPropertyValue('--ex-w')),H=Number(s.getPropertyValue('--ex-h'));
       const scale=r.width/i.naturalWidth;
       const xy=[(bb.left+e.clientLeft-r.left)/scale,(bb.top+e.clientTop-r.top)/scale];
       return Math.max(Math.abs(xy[0]-W*Number(s.getPropertyValue('--ex-x'))),Math.abs(xy[1]-W*Number(s.getPropertyValue('--ex-y'))),Math.abs(e.clientWidth/scale-W),Math.abs(e.clientHeight/scale-H));
      });
      assert.ok(delta<=2,'visible layer crop differs from its original region: '+delta);++states;
     }
     for(const tab of await p.locator('.tour-tabs a').all()){
      await use(tab);const selector=await tab.getAttribute('href');
      for(const i of await p.locator(selector+' img:visible').all())await i.evaluate(x=>x.decode());
      ++states;
     }
     for(const tab of await p.locator('[data-lr-page],[data-lh-state]').all()){
      await use(tab);assert.equal(await tab.getAttribute('aria-pressed'),'true');++states;
     }
    }
    if(process.env.PV_QA_TRACE)console.log('media '+width+' '+file+' done');
   }
  }finally{await ctx.close()}
 }
 console.log(media.length+' published rasters/videos decoded; '+placements+' rendered raster placements and '+states+' interactive media checks');
};
