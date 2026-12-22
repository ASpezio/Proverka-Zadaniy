// Real pixels from local synthetic TIFF + AVIF through preview, preparation and
// the grading provider wire format. No Office, Store extension, network or real student data.
"use strict";
const assert=require("node:assert/strict"),fs=require("node:fs"),os=require("node:os"),path=require("node:path"),http=require("node:http");
const {once}=require("node:events"),{chromium}=require("playwright"),testServers=require("./audit_smoke_server");
(async()=>{
  const temp=fs.mkdtempSync(path.join(os.tmpdir(),"pv-raster-"));
  const file=(n)=>path.join(__dirname,"fixtures","raster",n);
  const tif=file("two-pages.tiff"),av=file("still.avif"), calls=[];
  const servers=testServers();
  const fake=http.createServer(async(req,res)=>{
    let body="";for await(const chunk of req)body+=chunk;
    res.setHeader("Content-Type","application/json");res.setHeader("Connection","close");
    if(req.method!=="POST")return res.end('{"data":[]}');
    const data=JSON.parse(body),parts=data.messages.flatMap(m=>Array.isArray(m.content)?m.content:[]);
    const image=parts.find(p=>p.type==="image_url")?.image_url.url;
    if(image)calls.push(image);
    const msg=image ? "Учебная страница: материал для проверки." : JSON.stringify({grade:5,completeness:100,summary:"Проверено",tasks:[],ai_detected:false,ai_confidence:0,errors:[],rubric:[],variant:""});
    res.end(JSON.stringify({choices:[{finish_reason:"stop",message:{role:"assistant",content:msg}}]}));
  });
  let browser;
  try {
    fake.listen(0,"127.0.0.1");await once(fake,"listening");
    const {api,base}=await servers.server(path.join(temp,"profile"));
    await api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},providers:[{id:"pixels",kind:"lmstudio",name:"Тест",model:"fixture-vision",base_url:"http://127.0.0.1:"+fake.address().port+"/v1",retries:0}],active_provider:"pixels",sound:false,animations:false,cache_results:false,concurrency:1,double_check:{enabled:false}}});
    const invalid=path.join(temp,"corrupt.tif");fs.writeFileSync(invalid,"not an image");
    await assert.rejects(api("doc_view",{path:invalid}));
    const broken=await api("add_paths",{kind:"works",paths:[invalid],free_check:true});
    assert.equal(broken.added_ids.length,0);assert.ok(broken.errors.length);
    const t=await api("doc_view",{path:tif}),a=await api("doc_view",{path:av});
    assert.equal(t.frames.length,2);assert.ok(t.frames.every(src=>src.startsWith("data:image/png;base64,")));
    assert.ok(a.src.startsWith("data:image/avif;base64,"));
    const first=await api("add_paths",{kind:"works",paths:[tif],free_check:true}),second=await api("add_paths",{kind:"works",paths:[av],free_check:true});
    const [tid,aid]=[first,second].map(s=>{assert.equal(s.added_ids.length,1,JSON.stringify(s.errors)); return s.added_ids[0];});
    browser=await chromium.launch({executablePath:process.env.CHROMIUM ||process.env.PV_CHROMIUM ||undefined});
    const page=await browser.newPage();await page.goto(base);await page.locator("#app .page-head").waitFor();
    await page.evaluate(async()=>{ await refresh(); await prepareFiles(); });
    const details=await api("work",{id:aid});assert.deepEqual(details.prep,[]);
    const jpeg=(await api("work_image",{id:aid,page:0,preview:true})).src;
    assert.ok(jpeg.startsWith("data:image/jpeg;base64,"),"AVIF для модели — JPEG, а не переименованный AVIF");
    const colors=await page.evaluate(async(srcs)=>Promise.all(srcs.map(async src=>{
      const img=new Image();img.src=src;await img.decode();
      const c=document.createElement("canvas");c.width=img.width;c.height=img.height;
      const ctx=c.getContext("2d");ctx.drawImage(img,0,0);return [...ctx.getImageData(3,3,1,1).data];
    })),[...t.frames,a.src,jpeg]);
    assert.ok(colors[0][0]>colors[0][2]+80);
    for(const c of colors.slice(1))assert.ok(c[2]>c[0]+80,"декодер должен сохранить синий цвет второй страницы");
    const ids=[tid,aid], plan=await api("check_privacy",{action:"start_check",ids});
    await api("start_check",{ids,privacy_proof:plan.proof});
    for(let i=0;i<200 && calls.length<3;i++)await new Promise(r=>setTimeout(r,150));
    assert.deepEqual(calls.map(s=>s.slice(5,s.indexOf(";"))).sort(),["image/jpeg","image/png","image/png"]);
    assert.ok(calls.includes(jpeg));for(const frame of t.frames)assert.ok(calls.includes(frame),"каждая страница TIFF должна дойти до vision");
    const modalFile=path.join(temp,"Просмотр.tif");fs.copyFileSync(tif,modalFile);
    await page.evaluate(f=>openDocView(f),modalFile);
    const modal=page.getByRole("dialog",{name:path.basename(modalFile)});await modal.locator("[data-frame-next]").click();
    assert.match(await modal.innerText(),/Страница 2 из 2/);assert.equal(await modal.locator("img.wk-image").getAttribute("src"),t.frames[1]);
    console.log("OK — two distinct TIFF pages, still AVIF rendered and normalized, 3 actual vision images, paged viewer and failure diagnostics");
  }finally{if(browser)await browser.close();await servers.close();fake.close();fs.rmSync(temp,{recursive:true,force:true});}
})().catch(e=>{console.error(e);process.exitCode=1;});
