// Из корня: cargo build --release --manifest-path tools/devserver/Cargo.toml
// node tools/editions_smoke.js. Только одноразовые профили и локальная имитация модели.
"use strict";
const {chromium} = require("playwright");
const {once} = require("node:events");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const http = require("node:http");
const os = require("node:os");
const path = require("node:path");

(async () => {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(),"pv-modules-"));
  const {app,server,close} = require("./audit_smoke_server")();
  const installed = path.join(temp,path.basename(app));
  const seed = value => fs.writeFileSync(path.join(temp,"proverka-mode.txt"),value + "\r\n");
  const errors = [];
  let browser, calls = 0, release;
  const gate = new Promise(resolve => { release = resolve; });
  const fake = http.createServer(async (req,res) => {
    res.setHeader("Content-Type","application/json");
    res.setHeader("Connection","close");
    if (req.method !== "POST") return res.end('{"data":[]}');
    for await (const _ of req) { /* только вымышленная работа */ }
    calls++;
    await gate;
    const result = {grade:5,completeness:100,summary:"Сумма верна.",tasks:[{n:"1",status:"верно",comment:"Проверено"}],
      ai_detected:false,ai_confidence:0,ai_evidence:[],errors:[],rubric:[],variant:""};
    res.end(JSON.stringify({choices:[{finish_reason:"stop", message:{role:"assistant",content:JSON.stringify(result)}}]}));
  });
  try {
    fake.listen(0,"127.0.0.1");
    await once(fake,"listening");
    fs.copyFileSync(app,installed);
    const group="ТЕСТ-3", student="Пробников Макар", code="ПР 1";
    const file=path.join(temp,student+".txt");
    fs.writeFileSync(file,"Сумма двух чисел: 10 + 3 = 13.");
    const settings={updates:{mode:"manual"},sound:false,animations:false,journal_manual:true,journal_auto:true,
      providers:[{id:"test",kind:"openai",name:"Тест",model:"primary",base_url:"http://127.0.0.1:"+fake.address().port+"/v1",retries:0}],
      active_provider:"test",cache_results:false,concurrency:1};
    const legacy = path.join(temp,"legacy");
    fs.mkdirSync(legacy);
    fs.writeFileSync(path.join(legacy,"settings.json"),JSON.stringify({...settings,onboarded:true,teacher:"Примеров Ян"}));
    seed("journal");
    const old = await server(legacy,installed);
    const existing = (await old.api("state")).settings;
    assert.equal(existing.app_mode,"full");
    assert.equal(existing.teacher,"Примеров Ян");
    assert.equal(existing.journal_auto,true);
    const archive=path.join(temp,"settings.proverka");
    const parts={settings:true,curriculum:false,session:false,journal:false,results:false,looks:false,files:false};
    await old.api("export_all",{path:archive,parts});
    await old.stop();

    const data=path.join(temp,"fresh");
    let source=await server(data,installed);
    const api=(method,payload)=>source.api(method,payload);
    const mode=async()=> (await api("state")).settings.app_mode;
    assert.equal(await mode(),"journal");
    await api("set_settings",{settings});
    await assert.rejects(api("start_check"),/модул|проверк/i);
    await assert.rejects(api("set_app_mode",{app_mode:"other"}));
    const params={group,names:[student]};
    const plan=await api("operation_preview",{target:"journal_roster",params});
    await api("operation_apply",{target:"journal_roster",params,revision:plan.revision});
    await api("journal_set",{group,student,code,grade:3});

    browser=await chromium.launch({executablePath:process.env.CHROMIUM || process.env.PV_CHROMIUM || undefined});
    const page=await browser.newPage({viewport:{width:1250,height:850},reducedMotion:"reduce"});
    page.setDefaultTimeout(15000);
    page.on("pageerror",error=>errors.push(error.message));
    const steps=()=>page.locator(".step[data-view]:visible").evaluateAll(items=>items.map(el=>el.dataset.view));
    const open=async(name,first=false)=>{
      await page.goto(source.base+(first?"/?firstrun":""));
      await page.waitForFunction(mode=>document.body.dataset.appMode===mode,name);
      if (first) {
        await page.locator("#frOk").waitFor();
        if (name==="journal") assert.equal(await page.locator('input[name="frP"]:visible').count(),0);
        await page.click("#frOk");
      if(await page.locator('input[name="frV"][value="off"]').count())await page.check('input[name="frV"][value="off"]');
      await page.click("#frOk");
        if(name!=="checking"){await page.locator('[name=frStorage][value=keep]:checked').waitFor();await page.click("#frOk");}
        else assert.equal(await page.locator('[name=frStorage]').count(),0);
        await page.locator("#frStyle").waitFor();await page.click("#frOk");
        await page.locator("#frOk").waitFor({state:"detached"});
      }
      await page.locator("#view .page-head").waitFor();
    };
    const change=async name=>{
      await page.click("#setBtn");
      await page.locator("#sModules #sMode").waitFor();
      const before=await mode();
      assert.equal(await page.inputValue("#sMode"),before);
      if (before==="journal") assert.equal(await page.locator("#sPerf:visible,#sSubjects:visible").count(),0);
      await page.selectOption("#sMode",name);
      await page.click("#sModeApply");
      await page.waitForFunction(mode=>document.body.dataset.appMode===mode && !document.querySelector("#drawer.on"),name);
      assert.equal(await mode(),name);
    };

    // Сначала закрывается окно приложения, потом его локальное ядро. Шапка
    // журнала появляется до ответа journal; проверяем, что до выключения
    // реально отрисовались оценки. Ошибки работающего окна не игнорируем.
    const stopApp=async()=>{
      if(await mode()==="journal") await page.locator(".jt td.cell").first().waitFor();
      assert.deepEqual(errors,[]);
      await page.goto("about:blank");
      await source.stop();
    };

    await open("journal",true);
    assert.deepEqual(await steps(),["journal"]);
    assert.equal(await page.locator("#jAdd:visible,#modelPill:visible").count(),0);
    for(const id of ["#jAttestation","#jImp",'[data-jexp="xlsx"]','#jMode [data-m="att"]'])
      await page.locator(id).waitFor();
    await page.click(".jt td.cell");
    await page.click('#jc [data-g="4"]');
    await page.click("#jcSave");
    await page.locator("#drawer.on").waitFor({state:"detached"});
    const grades=async()=> (await api("journal")).groups.find(g=>g.name===group).students
      .flatMap(row=>Object.values(row.cells).map(c=>c.grade));
    assert.deepEqual(await grades(),[4]);
    await page.evaluate(()=>go("check"));
    assert.equal(await page.locator("#runBtn:visible").count(),0);
    assert.equal(calls,0);
    const journal=()=>fs.readFileSync(path.join(data,"journal.json"));
    const snapshot=journal();
    await change("checking");
    assert.ok(!(await steps()).includes("journal"));
    await page.evaluate(()=>go("journal"));
    assert.equal(await page.locator("#jBody:visible").count(),0);
    await page.click('[data-view="works"]');
    await page.selectOption("#addGroup",group);
    await page.click("#wRoster");
    await page.locator(".modal-veil.on").getByRole("button",{name:group,exact:true}).click();
    await page.locator('#rgBody [data-f="name"]').first().waitFor();
    assert.equal(await page.inputValue('#rgBody [data-f="name"]'),student);
    await page.click("#drawerClose");
    await page.selectOption("#addAssignment","__free");
    page.once("dialog",dialog=>dialog.accept(file));
    await page.click('[data-pick="works"][data-dir="0"]');
    await page.waitForFunction(()=>works().length===1);
    await page.click('[data-view="check"]');
    await page.click("#runBtn");
    await page.waitForFunction(()=>S.run.running);
    await assert.rejects(api("set_app_mode",{app_mode:"full"}),/провер|заверш/i);
    release();
    await page.waitForFunction(()=>!S.run.running && works()[0]?.outcome.status==="done");
    assert.equal(calls,1);
    const work=(await api("state")).works[0];
    assert.equal(work.outcome.final_grade,5);
    await page.click('[data-view="report"]');
    await page.locator(".report-table .row").waitFor();
    assert.equal(await page.locator("#toJournal:visible").count(),0);
    const report=path.join(temp,"report.xlsx");
    page.once("dialog",dialog=>dialog.accept(report));
    const saved=page.waitForResponse(r=>r.url()===source.base+"/api/export");
    await page.click("#reportGrades");
    assert.ok((await saved).ok());
    assert.equal(fs.readFileSync(report).toString("ascii",0,2),"PK");
    await api("set_override",{id:work.id,grade:4.5});
    await assert.rejects(api("journal_add"),/журнал|полн/i);
    await assert.rejects(api("journal_set",{group,student,code,grade:2}),/журнал/i);
    await assert.rejects(api("operation_preview",{target:"journal_fill",params:{group,codes:[code],grade:2}}),/журнал/i);
    assert.ok(journal().equals(snapshot),"В режиме проверки изменился журнал");
    const restored=await api("import_all",{path:archive,parts});
    assert.equal(restored.settings.app_mode,"checking");
    assert.equal(restored.settings.teacher,"Примеров Ян");
    await stopApp();

    // Установщик заменил exe и начальный маркер, но не режим уже выбранного профиля.
    seed("full");
    fs.copyFileSync(app,installed);
    source=await server(data,installed);
    await open("checking");
    assert.ok(!(await steps()).includes("journal"));
    assert.equal((await api("state")).works[0].outcome.final_grade,4.5);
    await change("full");
    assert.ok((await steps()).includes("journal"));
    assert.equal((await api("state")).settings.journal_auto,true);
    assert.deepEqual(await grades(),[4]);
    await page.click('[data-view="journal"]');
    await page.locator("#jAdd").waitFor();
    await page.click('[data-view="report"]');
    await page.locator("#toJournal").waitFor();
    await change("journal");
    await stopApp();
    seed("checking");
    source=await server(data,installed);
    await open("journal");
    assert.deepEqual(await grades(),[4]);
    await stopApp();
    source=await server(path.join(temp,"new-checking"),installed);
    await open("checking",true);
    assert.ok((await steps()).includes("check"));
    assert.ok(!(await steps()).includes("journal"));
    assert.deepEqual(errors,[]);
    console.log("OK: обновление старого профиля, первый запуск, переключение модулей, оценки, выгрузка, отсутствие автозаписи и перенос настроек.");
  } finally {
    release();
    await browser?.close();
    await close();
    fake.closeAllConnections();
    fake.close();
    fs.rmSync(temp,{recursive:true,force:true});
  }
})().catch(error=>{console.error(error);process.exitCode=1;});
