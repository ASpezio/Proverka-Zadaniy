// Real Word, Excel and PowerPoint 97–2003 binaries, native parser/viewer and the
// exact HTTP request from the grading pipeline. No installed Office needed.
// cargo build --release --manifest-path tools/devserver/Cargo.toml && node tools/legacy_office_smoke.js
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const http = require("node:http");
const os = require("node:os");
const path = require("node:path");
const {once} = require("node:events");
const {chromium} = require("playwright");
const testServers = require("./audit_smoke_server");

const fixture = (...parts) => path.join(__dirname, "fixtures", "legacy-office", ...parts);
const oleMagic = Buffer.from("d0cf11e0a1b11ae1", "hex");
const docText = ["Рассчитайте стоимость партии.", "Укажите количество, цену и итог.", "Материал", "Партия", "Фанера", "Опытная", "Конец инструкции."];
const slideText = ["Ход вычисления", "Сначала берём количество.", "Затем умножаем на цену.",
  "Вывод по партии", "Стоимость проверена.", "Единица измерения: рубли."];
function ordered(text, fragments, label) {
  let after = 0;
  for (const fragment of fragments) {
    const index = text.indexOf(fragment, after);
    assert.ok(index >= after, label + ": пропущен или переставлен фрагмент «" + fragment + "»");
    after = index + fragment.length;
  }
}
function checkPrompt(text) {
  // The actual formula and its stored result must stay distinct in the request.
  ordered(text, docText, "DOC в запросе");
  ordered(text, slideText, "PPT в запросе");
  for (const [address,value] of [["A1","Количество"], ["B1","Цена"], ["C1","Итого"],
    ["A2","7"], ["B2","12.5"], ["A1","Контрольная партия"]])
    assert.ok(text.includes(address + ": " + value), "XLS: " + address + ": " + value);
  ordered(text, ["Лист «Расчёт»", "C2:", "A2*B2", "сохранённый результат: 87.5", "Лист «Сверка»"], "XLS в запросе");
}
function fakeProvider(calls) {
  return http.createServer(async (req,res) => {
    res.setHeader("Content-Type","application/json");
    res.setHeader("Connection","close");
    if (req.method !== "POST") return res.end('{"data":[]}');
    let body = "";
    req.setEncoding("utf8");
    for await (const chunk of req) body += chunk;
    const request = JSON.parse(body);
    calls.push(request);
    if(request.messages?.some(m=>Array.isArray(m.content)&&m.content.some(part=>part.type==="image_url"))) {
      return res.end(JSON.stringify({choices:[{finish_reason:"stop",message:{role:"assistant",content:"На рисунке синий прямоугольник и оранжевый круг."}}]}));
    }
    const result = {grade:5,completeness:100,summary:"Комплект проверен.",
      tasks:[{n:"1",status:"верно",comment:"Расчёт выполнен"}],
      ai_detected:false,ai_confidence:0,ai_evidence:[],errors:[],rubric:[],variant:""};
    res.end(JSON.stringify({choices:[{finish_reason:"stop", message:{role:"assistant",content:JSON.stringify(result)}}]}));
  });
}
(async () => {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), "pv-legacy-office-"));
  const originals = new Map();
  function copy(src, name) {
    const bytes = fs.readFileSync(fixture(src));
    assert.deepEqual(bytes.subarray(0,8),oleMagic,"В тест подставили OOXML, переименованный в старое расширение");
    const file = path.join(temp,name);
    fs.writeFileSync(file,bytes); originals.set(file,bytes); return file;
  }
  const task = copy("assignment.doc", "ПР1.doc");
  const work = copy("calculation.xls", "ПР1 Лесовиков Мирон.xls");
  const attachment = copy("conclusion.ppt", "ПР1 Лесовиков Мирон приложение.ppt");
  const servers = testServers(), calls = [], errors = [], fake = fakeProvider(calls);
  let browser;
  try {
    fake.listen(0,"127.0.0.1");
    await once(fake,"listening");
    const {base,api} = await servers.server(path.join(temp, "профиль"));
    await api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},providers:[{
      id:"office",kind:"openai",name:"Тест Office",model:"legacy-office-test",
      base_url:"http://127.0.0.1:" + fake.address().port + "/v1",retries:0
    }],active_provider:"office",sound:false,animations:false,cache_results:false,concurrency:1,double_check:{enabled:false}}});
    const views = await Promise.all([task,work,attachment].map(file=>api("doc_view",{path:file})));
    const [doc,xls,ppt] = views;
    assert.deepEqual(views.map(v=>v.kind),["legacy-doc","xlsx","legacy-ppt"]);
    for (const view of views) { assert.equal(view.legacy,true); assert.equal(view.editable,false); assert.ok(view.note); }
    assert.match(xls.note,/сохранённый результат, без пересчёта/u);
    assert.match(doc.note,/Вёрстка, рисунки/u);
    assert.match(ppt.note,/PNG\/JPEG/u);
    ordered(doc.paragraphs.join("\n"),docText,"Просмотр DOC");
    assert.deepEqual(xls.sheets.map(s=>s.name),["Расчёт","Сверка"]);
    const cells = xls.sheets[0].cells;
    assert.deepEqual([cells.A2.num,cells.B2.num,cells.C2.num],[7,12.5,87.5]);
    assert.equal(cells.C2.f,true); assert.equal(cells.C2.cached,true);
    assert.match(cells.C2.raw,/A2\*B2/u);
    assert.equal(xls.sheets[1].cells.A1.v,"Контрольная партия");
    assert.equal(ppt.slides.length,2);
    ordered(ppt.slides[0].paragraphs.join("\n"),slideText.slice(0,3),"Слайд 1");
    ordered(ppt.slides[1].paragraphs.join("\n"),slideText.slice(3),"Слайд 2");
    for (const file of originals.keys()) {
      await assert.rejects(api("doc_save",{path:file,edits:{}}),/только для просмотра/iu);
      const bad = path.join(temp,"Повреждённый" + path.extname(file));
      fs.writeFileSync(bad,originals.get(file).subarray(0,400));
      await assert.rejects(api("doc_view",{path:bad}));
      for (const kind of ["works","tasks"]) {
        const state=await api("add_paths",{kind,paths:[bad],free_check:true,group:"Тест"});
        assert.equal(state.added_ids.length,0); assert.ok(state.errors.length);
      }
    }
    // LibreOffice produced password-to-open DOC and XLS. For PPT the semantic
    // negative control only declares protection in its CurrentUserAtom.
    const lockedFiles=["doc","xls"].map(ext=>copy("locked."+ext,"С паролем."+ext));
    const protectedPpt=Buffer.from(originals.get(attachment));
    const editableToken=Buffer.from("5fc091e3","hex"); // MS-PPT unprotected headerToken
    const at=protectedPpt.indexOf(editableToken);
    assert.ok(at>=0 && at===protectedPpt.lastIndexOf(editableToken));
    protectedPpt.writeUInt32LE(0xf3d1c4df,at);
    const flagged=path.join(temp,"Отметка защиты.ppt"); fs.writeFileSync(flagged,protectedPpt);
    for (const file of [...lockedFiles,flagged]) {
      const protectedError=/парол|зашифр/iu;
      await assert.rejects(api("doc_view",{path:file}),protectedError);
      for (const kind of ["works","tasks"]) {
        const rejected=await api("add_paths",{kind,paths:[file],free_check:true,group:"Тест"});
        assert.equal(rejected.added_ids.length,0); assert.match(rejected.errors.join(" "),protectedError);
      }
    }
    assert.equal(calls.length,0,"Защищённые и повреждённые файлы нельзя отправлять провайдеру");
    const group="Тест-1", params={group,names:["Лесовиков Мирон"]};
    const plan=await api("operation_preview",{target:"journal_roster",params});
    await api("operation_apply",{target:"journal_roster",params,revision:plan.revision});
    browser = await chromium.launch({executablePath:process.env.CHROMIUM || process.env.PV_CHROMIUM || undefined});
    const page = await browser.newPage({viewport:{width:950,height:760},reducedMotion:"reduce"});
    page.setDefaultTimeout(15000);
    page.on("pageerror", e=>errors.push(e.message));
    await page.goto(base);
    await page.locator("#app .page-head").waitFor();
    async function pick(kind,file) {
      page.once("dialog", dialog=>dialog.accept(file));
      await page.locator('[data-pick="'+kind+'"][data-dir="0"]').click();
    }
    async function open(file,opener) {
      await opener.click();
      const dlg=page.getByRole("dialog",{name:path.basename(file)});
      await dlg.locator(".lo-notice:visible").waitFor();
      assert.equal(await dlg.locator("#dvEdit,#dvSave,#dvSaveAs").count(),0);
      return dlg;
    }
    async function close(dlg,opener) {
      await page.keyboard.press("Escape"); await dlg.waitFor({state:"detached"});
      assert.equal(await opener.evaluate(el=>el===document.activeElement),true);
    }
    await page.click('[data-view="tasks"]');
    await pick("tasks", task);
    await page.waitForFunction(()=>S.state.tasks.length===1 && S.state.sets.length===1);
    const set = (await api("state")).sets[0].id;
    const taskOpen=page.locator("[data-view-doc]").first(), docUI=await open(task,taskOpen);
    ordered(await docUI.locator(".lo-paper").innerText(),docText.slice(0,6),"DOC на экране");
    await docUI.getByRole("button",{name:"Следующий фрагмент"}).click();
    assert.match(await docUI.locator(".lo-paper").innerText(),/Конец инструкции\./u);
    await close(docUI,taskOpen);

    const intake=await api("intake_plan",{kind:"works",paths:[work,attachment],group,code:set});
    assert.equal(intake.rows.length,2);
    assert.ok(intake.rows.every(row=>!row.warnings.length),JSON.stringify(intake.rows));
    assert.deepEqual(intake.rows.map(row=>row.kind).sort(),["excel","powerpoint"]);
    assert.equal(intake.rows[0].bundle,intake.rows[1].bundle,"XLS и PPT одной подтверждённой сдачи должны объединяться");
    await page.click('[data-view="works"]');
    await page.selectOption("#addGroup",group); await page.selectOption("#addAssignment",set);
    await pick("works",work); await page.waitForFunction(()=>S.state.works.length===1);
    const id=(await api("state")).works[0].id;
    const xlsOpen=page.locator('tr[data-id="'+id+'"] [data-view-doc]'), xlsUI=await open(work,xlsOpen);
    const c2=xlsUI.locator('.dv-grid td[data-ref="C2"]');
    assert.equal(await c2.innerText(),"87.5"); await c2.click();
    assert.match(await xlsUI.locator("#dvFx").inputValue(),/A2\*B2/u);
    await xlsUI.getByRole("button",{name:"Сверка",exact:true}).click();
    assert.equal(await xlsUI.locator('.dv-grid td[data-ref="A1"]').innerText(),"Контрольная партия");
    await close(xlsUI,xlsOpen);

    const extra=await api("add_paths",{kind:"works",paths:[attachment],group,code:set});
    assert.equal(extra.added_ids.length,1);
    const combined=await api("merge_works",{ids:[id,extra.added_ids[0]]});
    assert.equal(combined.works.length,1);
    assert.ok(combined.works[0].source_paths.includes(attachment));
    checkPrompt((await api("prompt_preview",{id})).user);
    await page.reload(); await page.click('[data-view="check"]'); await page.click("#runBtn");
    await page.waitForFunction(()=>!S.run.running && works().length===1 && works()[0].outcome.status==="done");
    const actual=calls.find(call=>call.model==="legacy-office-test" && Array.isArray(call.messages));
    assert.ok(actual,"Штатный конвейер не отправил запрос локальному тестовому провайдеру");
    checkPrompt(actual.messages.filter(m=>m.role==="user").map(m=>m.content).join("\n"));
    await page.locator('.q-item[data-id="'+id+'"] .q-name').click();
    await page.locator("#drawer.on #wkFile").selectOption("1");
    const drawer=page.locator("#drawer.on");
    await drawer.locator(".dv-slide").waitFor();
    ordered(await drawer.locator(".dv-slide").innerText(),slideText.slice(0,3),"Вложенный слайд 1");
    await drawer.locator('[data-sl="1"]').click();
    ordered(await drawer.locator(".dv-slide").innerText(),slideText.slice(3),"Вложенный слайд 2");
    await drawer.locator("#dvPptText").click();
    ordered(await drawer.locator(".lo-slide-text").innerText(),slideText.slice(3),"Текст слайда 2");
    await page.keyboard.press("Escape"); await drawer.waitFor({state:"hidden"});
    // Same synthetic deck, saved in the two real formats. Inspect actual rendered pixels and
    // element placement in the application's modal, not a reconstruction in a test page.
    const readings=[];
    for(const extension of ["ppt","pptx"]) {
      const file=path.resolve(__dirname,"fixtures","ppt-layout","layout."+extension);
      const model=await api("doc_view",{path:file});
      assert.equal(model.slides.length,2);
      if (extension==="ppt") assert.equal(model.slides[0].shapes[0].paras[0].sz,32,"Заголовок сохраняет явные 32 пт");
      assert.equal(model.slides[0].shapes.length,4,extension+" has 4 authored shapes");
      await page.evaluate(f=>{void openDocView(f);},file);
      const dlg=page.getByRole("dialog",{name:path.basename(file)});
      const stage=dlg.locator(".dv-slide");
      await stage.waitFor(); await stage.locator("img").evaluate(i=>i.decode());
      assert.match(await stage.innerText(),/Две фигуры/u);
      const reading=await stage.evaluate(el=>{
        const rect=el.getBoundingClientRect();
        const pic=el.querySelector("img");
        const cv=document.createElement("canvas");cv.width=pic.naturalWidth;cv.height=pic.naturalHeight;
        const ctx=cv.getContext("2d");ctx.drawImage(pic,0,0);
        const pixel=(x,y)=>Array.from(ctx.getImageData(x,y,1,1).data).slice(0,3);
        return {size:[pic.naturalWidth,pic.naturalHeight],pixels:[pixel(40,40),pixel(132,45)],
          shapes:[...el.querySelectorAll(".dv-shape")].map(e=>{
            const b=e.getBoundingClientRect();return {x:(b.x-rect.x)/rect.width,y:(b.y-rect.y)/rect.height,
            w:b.width/rect.width,h:b.height/rect.height,color:getComputedStyle(e).backgroundColor};
          })};
      });
      assert.deepEqual(reading.size,[192,96]); assert.deepEqual(reading.pixels,[[21,61,99],[233,154,70]]);
      assert.equal(reading.shapes[1].color,"rgb(36, 99, 138)");assert.equal(reading.shapes[2].color,"rgb(233, 150, 68)");
      readings.push(reading);
      if(process.env.PV_PPT_SCREENSHOTS) {await page.waitForFunction(()=>!document.querySelector("#toasts .toast"));fs.mkdirSync(process.env.PV_PPT_SCREENSHOTS,{recursive:true});await dlg.screenshot({path:path.join(process.env.PV_PPT_SCREENSHOTS,"layout-"+extension+".png")});}
      await dlg.locator('[data-sl="0"]').focus();await page.keyboard.press("ArrowRight");
      assert.match(await stage.innerText(),/Второй слайд/u);
      assert.equal(await dlg.locator('[data-sl="1"]').getAttribute("aria-pressed"),"true");
      if(extension==="ppt"){
        await page.setViewportSize({width:430,height:800});
        await dlg.locator(".dv-compact-deck").waitFor();
        const rect=await stage.boundingBox();
        assert.ok(rect.x>=0 && rect.x+rect.width<=431,"Слайд не должен уходить за край экрана");
        if(process.env.PV_PPT_SCREENSHOTS) await dlg.screenshot({path:path.join(process.env.PV_PPT_SCREENSHOTS,"layout-mobile-ppt.png")});
        await page.setViewportSize({width:950,height:760});
      }
      await page.keyboard.press("Escape");await dlg.waitFor({state:"detached"});
    }
    for (let i=0;i<4;i++) for (const prop of ["x","y","w","h"]) {
      assert.ok(Math.abs(readings[0].shapes[i][prop]-readings[1].shapes[i][prop])<0.003,"Расхождение координат PPT/PPTX: "+i+" "+prop);
    }
    const illustrated=path.resolve(__dirname,"fixtures","ppt-layout","layout.ppt");
    const addPic=await api("add_paths",{kind:"works",paths:[illustrated],group,code:set,free_check:true});
    const picId=addPic.added_ids[0];assert.ok(picId);
    const oldPic=await api("work_image",{id:picId,page:0,preview:true});
    assert.match(oldPic.src,/^data:image\/png;base64,/u);
    await assert.rejects(api("work_image",{id:picId,page:1,preview:true}),/не найдено/iu);
    const planBefore=await api("check_privacy",{action:"start_check",ids:[picId]});
    assert.equal(planBefore.image_access,false,"Профиль API облачного типа по умолчанию не получает изображения");
    const settings=(await api("state")).settings;
    const providers=settings.providers.map(p=>p.id==="office"?{...p,kind:"llamacpp"}:p);
    await api("set_settings",{settings:{...settings,providers}});
    const localPlan=await api("check_privacy",{action:"start_check",ids:[picId]});
    assert.equal(localPlan.image_access,true);
    await api("start_check",{ids:[picId],privacy_proof:localPlan.proof});
    // The browser's async waitForFunction predicate can settle on a truthy
    // Promise before its HTTP request finishes. Poll the real engine from Node
    // and only inspect captured requests after a terminal result is observed.
    const deadline=Date.now()+30000;let outcome;
    while(Date.now()<deadline){
      outcome=(await api("state")).works.find(w=>w.id===picId)?.outcome;
      if(outcome?.status==="done")break;
      if(outcome?.status==="error")throw Error("Проверка PPT завершилась ошибкой: "+JSON.stringify(outcome));
      await new Promise(resolve=>setTimeout(resolve,80));
    }
    assert.equal(outcome?.status,"done","Не завершилась проверка PPT: "+JSON.stringify(outcome));
    const rasterCalls=calls.flatMap(r=>(r.messages||[]).flatMap(m=>Array.isArray(m.content)?m.content.filter(p=>p.type==="image_url"):[]));
    assert.deepEqual(rasterCalls.map(p=>p.image_url.url),[oldPic.src],"Один используемый PNG, два слайда: штатный vision-канал видит исходные байты один раз");
    const graded=calls.flatMap(r=>(r.messages||[])).some(m=>typeof m.content==="string"&&m.content.includes("Две фигуры")&&m.content.includes("оранжевый круг"));
    assert.ok(graded,"Результат штатного распознавания вместе с текстом PPT должен дойти до проверяющей модели");
    for (const [file,original] of originals) assert.deepEqual(fs.readFileSync(file),original,"Изменён оригинал "+path.basename(file));
    assert.deepEqual(errors,[]);
    console.log("Legacy Office OK: настоящие DOC/XLS/PPT, фрагменты DOC, листы и сохранённая формула XLS, слайды PPT, условие + работа + вложение, реальный запрос с ограничениями, отказ от защищённых/битых файлов, Escape, оригиналы не изменены.");
  } finally {
    await browser?.close(); await servers.close();
    if (fake.listening) await new Promise(resolve=>fake.close(resolve));
    fs.rmSync(temp,{recursive:true,force:true});
  }
})().catch(err=>{console.error(err);process.exitCode=1;});
