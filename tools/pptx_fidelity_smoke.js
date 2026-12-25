"use strict";
// Real backend + application modal, no Office installation, network model or personal profile.
const fs=require("node:fs"),path=require("node:path"),os=require("node:os"),assert=require("node:assert/strict");
const {chromium}=require("playwright");
const {once}=require("node:events"),http=require("node:http");
const servers=require("./audit_smoke_server")(), dir=fs.mkdtempSync(path.join(os.tmpdir(),"pv-pptx-fidelity-"));
(async()=>{let browser;
  const calls=[];
  const provider=http.createServer(async(req,res)=>{
    res.setHeader("Content-Type","application/json");
    res.setHeader("Connection","close");
    if(req.method!=="POST")return res.end('{"data":[]}');
    let body="";for await(const chunk of req)body+=chunk;
    calls.push(JSON.parse(body));
    const result={grade:5,completeness:100,summary:"Синтетическая работа проверена.",tasks:[{n:"1",status:"верно",comment:"Материал получен"}],ai_detected:false,ai_confidence:0,ai_evidence:[],errors:[],rubric:[],variant:""};
    res.end(JSON.stringify({choices:[{finish_reason:"stop",message:{role:"assistant",content:JSON.stringify(result)}}]}));
  });
  try {
    provider.listen(0,"127.0.0.1");await once(provider,"listening");
    const {api,base}=await servers.server(dir);
    await api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},providers:[{id:"ppt-fixture",kind:"openai",name:"Тестовый локальный",model:"ppt-fixture",base_url:"http://127.0.0.1:"+provider.address().port+"/v1",retries:0}],active_provider:"ppt-fixture",journal_auto:false,cache_results:false,concurrency:1,double_check:{enabled:false},sound:false,animations:false}});
    browser=await chromium.launch({executablePath:process.env.PV_CHROMIUM});
    const page=await browser.newPage({viewport:{width:1440,height:940},reducedMotion:"reduce"});
    const errors=[];page.on("pageerror",error=>errors.push(String(error)));
    await page.goto(base);await page.locator("#app .page-head").waitFor();
    const ids=[];
    for(const name of ["design","objects"]) {
      const file=path.join(__dirname,"fixtures","pptx-fidelity",name+".pptx"),before=fs.readFileSync(file);
      const model=await api("doc_view",{path:file});
      const {added_ids}=await api("add_paths",{kind:"works",paths:[file],group:"Синтетическая группа",free_check:true});
      assert.equal(added_ids.length,1);ids.push(added_ids[0]);
      const {user:prompt}=await api("prompt_preview",{id:added_ids[0]});
      await page.evaluate(f=>{void openDocView(f);},file);
      const dlg=page.getByRole("dialog",{name:path.basename(file)}), stage=dlg.locator(".dv-slide");
      await stage.waitFor();await page.evaluate(()=>document.fonts.ready);
      if(name==="design"){
        const title=stage.getByText("Синтетический аналитический отчёт");
        assert.equal(await title.evaluate(e=>getComputedStyle(e).color),"rgb(255, 255, 255)");
        assert.ok(await title.evaluate(e=>parseFloat(getComputedStyle(e).fontSize))>20);
        assert.ok((await stage.evaluate(e=>getComputedStyle(e).backgroundImage)).includes("linear-gradient"));
        assert.equal(await stage.locator('[data-ppt-geom="hexagon"] path').count(),1);
        assert.ok(prompt.includes("Синтетический аналитический отчёт"));assert.ok(!prompt.toLowerCase().includes("невидимый текст"));
        await dlg.locator('[data-sl="1"]').click();
        assert.equal(await stage.locator('.dv-ppt-chart svg').count(),1);
        for(const g of ["diamond","roundRect","rightArrow"])assert.equal(await stage.locator('[data-ppt-geom="'+g+'"]').count(),1);
        for(const s of ["А = 12","Б = 29","В = 17"])assert.ok(prompt.includes(s),s);
      }else{
        assert.equal(await stage.locator(".dv-chart").count(),1);
        assert.equal(await stage.locator('[data-ppt-geom="hexagon"]').count(),2);
        const first=model.slides[0].shapes.find(sh=>sh.t==="smart");
        assert.ok(first.children.every(sh=>sh.paras.every(p=>p.pi===-1 && p.locked===true)));
        await dlg.locator('[data-sl="1"]').click(); assert.equal(await stage.locator(".dv-sm-node").count(),2);
        for(const s of ["Исходные данные","Результат","Сценарий А = 73","Сценарий Б = 41"]) assert.ok(prompt.includes(s),s);
        await dlg.getByRole("button",{name:"Текст слайда"}).click();
        assert.match(await dlg.locator(".lo-slide-text").innerText(),/Результат/u);
        await dlg.getByRole("button",{name:"К макету слайда"}).click();
      }
      await page.keyboard.press("Escape");await dlg.waitFor({state:"detached"});
      assert.deepEqual(fs.readFileSync(file),before);
    }
    // Отправить обе разные презентации в локальный тестовый endpoint штатной
    // кнопкой проверки; проверяются именно байты входного запроса.
    await page.reload();await page.locator('#app .page-head').waitFor();
    await page.click('[data-view="check"]');await page.click("#runBtn");
    const deadline=Date.now()+30000;
    let works;
    while(Date.now()<deadline){
      const state=await api("state");works=state.works.filter(w=>ids.includes(w.id));
      if(works.length===2 && works.every(w=>w.outcome.status==="done")&&!state.running)break;
      assert.ok(works.every(w=>w.outcome.status!=="error"),JSON.stringify(works.map(w=>w.outcome)));
      await new Promise(resolve=>setTimeout(resolve,100));
    }
    assert.ok(works.length===2 && works.every(w=>w.outcome.status==="done"),"Проверка презентаций не завершилась");
    const payloads=calls.filter(c=>c.model==="ppt-fixture").map(c=>(c.messages||[]).filter(m=>m.role==="user").map(m=>typeof m.content==="string"?m.content:JSON.stringify(m.content)).join("\n"));
    assert.ok(payloads.some(t=>["Синтетический аналитический отчёт","А = 12","Б = 29","В = 17"].every(s=>t.includes(s))),"Первый PPTX не дошёл до проверяющей модели");
    assert.ok(payloads.some(t=>["Исходные данные","Результат","Сценарий А = 73","Сценарий Б = 41"].every(s=>t.includes(s))),"SmartArt и числовые ряды не дошли до модели");
    require("node:child_process").execFileSync(process.execPath,[path.join(__dirname,"ppt_shape_paint_smoke.js")],{stdio:"inherit"});
    assert.deepEqual(errors,[]);console.log("PPTX OK: titles/backgrounds, real silhouettes, editable origin, cached data, diagrams, fallback hierarchy and grading prompts.");
  }finally{await browser?.close();await servers.close();if(provider.listening)await new Promise(resolve=>provider.close(resolve));fs.rmSync(dir,{recursive:true,force:true});}
})().catch(err=>{console.error(err);process.exitCode=1;});
