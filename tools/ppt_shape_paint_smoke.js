"use strict";
// Synthetic file -> add as a submission -> Works / Open file -> screenshot of the real slide.
const fs=require("node:fs"),path=require("node:path"),os=require("node:os"),assert=require("node:assert/strict");
const {chromium}=require("playwright"),servers=require("./audit_smoke_server")(),dir=fs.mkdtempSync(path.join(os.tmpdir(),"pv-shape-paint-"));
(async()=>{let browser;
  try {
    const {api,base}=await servers.server(dir);
    await api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},animations:false,sound:false}});
    const file=path.join(__dirname,"fixtures","pptx-fidelity","shapes.pptx"),bytes=fs.readFileSync(file);
    const {added_ids}=await api("add_paths",{kind:"works",paths:[file],group:"Синтетическая группа",free_check:true});
    assert.equal(added_ids.length,1);
    browser=await chromium.launch({executablePath:process.env.PV_CHROMIUM});
    const page=await browser.newPage({viewport:{width:1600,height:950},reducedMotion:"reduce"}),errors=[];
    page.on("pageerror",error=>errors.push(String(error)));
    await page.goto(base);await page.locator('#app .page-head').waitFor();
    await page.locator('[data-view="works"]').first().click();
    await page.locator('button[data-view-doc]').first().click();
    const modal=page.getByRole("dialog",{name:"shapes.pptx"}),slide=modal.locator(".dv-openxml-slide");
    await slide.waitFor();await page.evaluate(()=>document.fonts.ready);
    const png=await slide.screenshot();
    if(process.env.PV_SHAPES_SHOT)fs.writeFileSync(process.env.PV_SHAPES_SHOT,png);
    // Inspect pixels in 1000x600 slide-space: alpha over white rather than opacity
    // of the parent; group fill; flipped custom contour; rotated group; both axes.
    const probes=await page.evaluate(async data=>{
      const img=new Image();img.src=data;await img.decode();
      const c=document.createElement("canvas");c.width=1000;c.height=600;
      const ctx=c.getContext("2d");ctx.drawImage(img,0,0,c.width,c.height);
      const at=(x,y)=>[...ctx.getImageData(x,y,1,1).data].slice(0,3);
      return [[100,100],[290,130],[500,130],[700,130],[960,60],[835,200],[870,475],[340,320],[680,367],[300,490]].map(p=>at(...p));
    },"data:image/png;base64,"+png.toString("base64"));
    console.log("Pixels:",JSON.stringify(probes));
    const near=(a,b,tol=5)=>assert.ok(a.every((v,i)=>Math.abs(v-b[i])<=tol),a+" != "+b);
    near(probes[0],[251,191,191]); // 25% red over white
    assert.ok(probes[1][0]>probes[2][0]+120,"gradient stop opacity");
    near(probes[3],[0,150,136]);near(probes[4],[127,56,187]);near(probes[5],[255,255,255]);near(probes[6],[238,153,85]);
    for(const i of [7,8,9])near(probes[i],[0,57,86],28);
    // The full line style (not only the theme color) and per-end dimensions.
    const [model]= (await api("doc_view",{path:file})).slides;
    const connectors=model.shapes.filter(s=>s.head==="diamond");
    assert.equal(connectors.length,3);assert.ok(connectors.every(s=>s.tail==="stealth" && s.linePt===3 && s.headWidth==="sm" && s.tailLength==="lg"));
    const markers=slide.locator('[data-ppt-geom="line"]').first().locator("marker");
    assert.equal(await markers.nth(0).getAttribute("markerWidth"),"2");assert.equal(await markers.nth(1).getAttribute("markerHeight"),"5");
    assert.ok((await markers.nth(1).locator("path").getAttribute("d")).includes("3 5"));
    assert.deepEqual(errors,[]);await page.keyboard.press("Escape");await modal.waitFor({state:"detached"});
    assert.deepEqual(fs.readFileSync(file),bytes);
    console.log("PPTX shape paint OK: transparency, gradient, nested group, custom flip, group rotation, horizontal/vertical connectors and inherited arrow styling.");
  }finally{await browser?.close();await servers.close();fs.rmSync(dir,{recursive:true,force:true});}
})().catch(err=>{console.error(err);process.exitCode=1;});
