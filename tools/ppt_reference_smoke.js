"use strict";
// Проверяет реальную карточку работы и чтение PNG. Подменён только ответ
// Office COM в тесте интеграции; это НЕ тест Windows или PowerPoint.
const fs=require("node:fs"),path=require("node:path"),os=require("node:os"),assert=require("node:assert/strict"),crypto=require("node:crypto");
const {chromium}=require("playwright"),servers=require("./audit_smoke_server")(),dir=fs.mkdtempSync(path.join(os.tmpdir(),"pv-ppt-reference-"));
(async()=>{let browser;
try{
  const {api,base}=await servers.server(dir);
  await api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},sound:false,animations:false}});
  const file=path.resolve("tools/fixtures/pptx-fidelity/objects.pptx"),initial=fs.readFileSync(file);
  const {added_ids:[id]}=await api("add_paths",{kind:"works",paths:[file],group:"Синтетическая группа",free_check:true});
  const prompt=(await api("prompt_preview",{id})).user;
  browser=await chromium.launch({executablePath:process.env.PV_CHROMIUM});
  const page=await browser.newPage({viewport:{width:1440,height:940},reducedMotion:"reduce"}),errors=[],native=[],bad=[];
  page.on("pageerror",e=>errors.push(String(e)));
  const revision=crypto.createHash("sha256").update(initial).digest("hex");
  const doc=await api("doc_view",{path:file});
  assert.equal(doc.source_revision,revision,"реальная SHA-256 ревизия исходника");
  await assert.rejects(api("ppt_native_slide",{path:file,slide:1,expected_slide_count:doc.slides.length,source_revision:revision,confirmed:true}),/Windows|PowerPoint/);
  await page.goto(base);await page.locator("#app .page-head").waitFor();
  await page.click('[data-view="works"]');await page.click('tr[data-id="'+id+'"] .item-title');
  const view=page.locator("#wkReader");
  await view.locator(".dv-slide").waitFor();
  const open=()=>view.getByRole("button",{name:"Вид PowerPoint"}).click();
  const pick=async arr=>{const [f]=await Promise.all([page.waitForEvent("filechooser"),view.getByRole("button",{name:"Выбрать PNG…"}).click()]);await f.setFiles(arr);};
  const image=view.locator(".dv-reference-img");
  const w=640,h=360;
  const samples=await page.evaluate(([w,h])=>[0,1].map(n=>{
    const c=document.createElement("canvas");c.width=w;c.height=h;const x=c.getContext("2d");x.fillStyle="#f8f5ed";x.fillRect(0,0,w,h);
    const labels=["Вопрос 1","Вопрос 2","Вопрос 3","Вопрос 4"];
    labels.forEach((v,i)=>{const a=35+i%2*297,b=35+Math.floor(i/2)*148;x.fillStyle=n?"#ba3618":"#176662";x.fillRect(a,b,276,128);x.fillStyle="white";x.font="23px sans-serif";x.fillText(v,a+51,b+71);});
    return c.toDataURL("image/png").split(",")[1];
  }),[w,h]);
  const files=samples.map((b,i)=>({name:"Слайд"+(i+1)+".png",mimeType:"image/png",buffer:Buffer.from(b,"base64")}));
  let hold=null,pending,fail=false;
  await page.route("**/api/ppt_native_slide",async route=>{
    const p=route.request().postDataJSON();native.push(p);
    if(fail)return route.fulfill({status:400,json:{error:"Нет открытого PowerPoint."}});
    if(pending){pending();pending=null;await new Promise(r=>hold=r);}
    await route.fulfill({json:{b64:samples[p.slide-1],width:w,height:h,slide:p.slide,count:2}});
  });
  page.on("request",r=>{if(r.method()==="POST"&&samples.some(s=>r.postData()?.includes(s)))bad.push(r.url());});
  await open();await pick([files[0]]);
  await view.getByRole("status").filter({hasText:"по одному файлу"}).waitFor();
  await pick([files[0],{...files[1],name:"Слайд01.png"}]);
  await view.getByRole("status").filter({hasText:"порядок"}).waitFor();
  await pick([files[1],{...files[0],buffer:Buffer.from("not PNG")}]);
  await view.getByRole("status").filter({hasText:"статический PNG"}).waitFor();
  await pick([files[1],files[0]]);await page.getByRole("button",{name:"Отмена",exact:true}).last().click();
  assert.equal(await image.count(),0);
  await pick([files[1],files[0]]);await page.getByRole("button",{name:"Показать PNG",exact:true}).click();
  const pixels=()=>image.evaluate(async e=>{await e.decode();const c=document.createElement("canvas");c.width=e.naturalWidth;c.height=e.naturalHeight;const x=c.getContext("2d");x.drawImage(e,0,0);return {w:c.width,h:c.height,b64:c.toDataURL("image/png").split(",")[1]};});
  const first=await pixels();assert.deepEqual(first,{w,h,b64:samples[0]});
  await view.locator('[data-sl="1"]').click();const second=await pixels();assert.equal(second.b64,samples[1]);
  await view.getByRole("button",{name:"Текст слайда"}).click();
  await view.locator(".lo-slide-text").filter({hasText:"Результат"}).waitFor();
  await view.getByRole("button",{name:"К макету слайда"}).click();await image.waitFor();
  assert.equal(native.length,0);
  if(process.env.PV_REFERENCE_SHOTS){fs.mkdirSync(process.env.PV_REFERENCE_SHOTS,{recursive:true});await view.screenshot({path:path.join(process.env.PV_REFERENCE_SHOTS,"png-reference.png")});}
  await open();await view.locator("[data-ppt-native]").click();await page.getByRole("button",{name:"Отмена",exact:true}).last().click();assert.equal(native.length,0);
  await view.locator("[data-ppt-native]").click();await page.getByRole("button",{name:"Получить слайд",exact:true}).last().click();
  await view.locator(".lo-slide-status").filter({hasText:"Снимок из открытого"}).waitFor();
  assert.deepEqual({...native[0],tz:undefined},{tz:undefined,path:file,slide:2,expected_slide_count:2,source_revision:revision,confirmed:true});
  assert.equal((await pixels()).b64,samples[1]);
  await open();fail=true;await view.locator("[data-ppt-native]").click();await page.getByRole("button",{name:"Получить слайд",exact:true}).last().click();
  await view.getByRole("status").filter({hasText:"выбрать PNG"}).waitFor();fail=false;
  const wait=new Promise(r=>pending=r);
  await view.locator("[data-ppt-native]").click();await page.getByRole("button",{name:"Получить слайд",exact:true}).last().click();await wait;
  await view.locator('[data-sl="0"]').click();hold();
  assert.equal((await pixels()).b64,samples[0]);
  assert.match(await view.locator(".lo-slide-status").innerText(),/PNG выбранного/);
  assert.equal(native.length,3);assert.deepEqual(bad,[]);assert.deepEqual(errors,[]);
  assert.deepEqual(fs.readFileSync(file),initial);
  assert.equal((await api("prompt_preview",{id})).user,prompt);
  console.log("OK: actual Work card; numbered imports, duplicates, incomplete/invalid sets, cancellation, pixel equality for both slides, source text/grades unchanged; explicit native bridge contract with late/error reply (mock only).");
}finally{await browser?.close();await servers.close();fs.rmSync(dir,{recursive:true,force:true});}
})().catch(e=>{console.error(e);process.exitCode=1;});
