// Запуск после cargo build --release --manifest-path tools/devserver/Cargo.toml:
// node tools/review_modes_smoke.js. Только временные данные и имитация модели на localhost.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const http = require("node:http");
const os = require("node:os");
const path = require("node:path");
const {spawn} = require("node:child_process");
const {once} = require("node:events");
const {chromium} = require("playwright");

async function listen(fn) {
  const s = http.createServer(fn);
  s.listen(0, "127.0.0.1");
  await once(s, "listening");
  return s;
}

(async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "pv-blind-"));
  const names = ["Пробников Макар", "Образцова Злата"];
  const files = names.map((x,i) => {
    const file = path.join(dir,x + ".txt");
    fs.writeFileSync(file, x + "\n" + ["Вычисление площади квадрата: дважды два равно четырём. Результат подтверждён.", "Измерение температуры: прибор показал двадцать градусов. Результат подтверждён."][i]);
    return file;
  });
  const errors = [], prompts = [];
  const fake = await listen(async (req,res) => {
    let source = "";
    req.setEncoding("utf8");
    for await (const chunk of req) source += chunk;
    res.setHeader("Content-Type","application/json");
    res.setHeader("Connection","close");
    if (!source) return res.end(JSON.stringify({data:[{id:"sample"}]}));
    const input = JSON.parse(source);
    prompts.push(input.messages?.map(m=>m.content).join("\n"));
    const grade = {grade:2, variant:"", summary:"Пробников Макар: пригодно для проверки.", errors:[],
      completeness:100, tasks:[], ai_detected:false, ai_confidence:0, ai_evidence:[],
      rubric:["Содержание","Обоснование","Полнота","Оформление"].map((name,i)=>({
        name, points:[30,22.5,20,10][i], comment:"Проверено", quote:"Результат подтверждён", confidence:1
      }))};
    await new Promise(resolve=>setTimeout(resolve,300));
    res.end(JSON.stringify({choices:[{finish_reason:"stop", message:{role:"assistant",content:JSON.stringify(grade)}}]}));
  });
  const reserve = await listen();
  const port = reserve.address().port;
  await new Promise(resolve=>reserve.close(resolve));
  const root = path.join(__dirname, "..");
  const bin = "devserver"+(process.platform==="win32"?".exe":"");
  const target = process.env.CARGO_TARGET_DIR || path.join(__dirname, "devserver/target");
  const svr = spawn(path.join(target,"release",bin), ["serve", String(port), "ui"], {
    cwd:root,env:{...process.env,PROVERKA_DATA:dir},stdio:["ignore","ignore","inherit"]
  });
  let browser,page;
  try {
    browser = await chromium.launch({executablePath:process.env.CHROMIUM || undefined});
    page = await browser.newPage({viewport:{width:1250,height:850}, reducedMotion:"reduce"});
    page.setDefaultTimeout(7500);
    page.on("pageerror", e => errors.push(e.message));
    await page.goto("http://127.0.0.1:"+port+"/");
    await page.waitForSelector('[data-view="works"]');
    await page.evaluate(async ({names, files, url})=>{
      const providers = (await api("state")).settings.providers;
      providers[0] = {...providers[0],base_url:url,model:"sample",num_ctx:8192};
      await api("set_settings",{settings:{providers, journal_auto:true, sound:false, animations:false}});
      const group = "Т-1";
      // Синтетическая настройка стенда: API снимка и применения без ожидания модального окна внутри evaluate.
      const rosterParams={group,names};
      const rosterPlan=await api("operation_preview",{target:"journal_roster",params:rosterParams});
      await api("operation_apply",{target:"journal_roster",params:rosterParams,revision:rosterPlan.revision});
      await api("add_paths",{kind:"works",paths:files,group,free_check:true});
      await refresh();
    },{names,files,url:"http://127.0.0.1:"+fake.address().port+"/v1"});
    const go = view => page.click('[data-view="'+view+'"]');
    const hidden = async selector => {
      const shown = await page.locator(selector).evaluate(el=>[el.innerText,...[...el.querySelectorAll("[title],input,textarea")].map(x=>(x.title||"")+" "+(x.value||""))].join("\n"));
      assert.doesNotMatch(shown, /Пробников|Макар|Образцова|Злата|pv-blind-/i);
      assert.match(shown,/Студент 0[12]/);
    };
    await go("works");
    await page.click("#freeRubricEdit");
    await page.selectOption("#frMode", "auto");
    assert.equal(await page.locator("[data-fr-panel]").count(),3);
    await page.fill('[data-fr-panel="report"] [data-fr-weight="0"]',"41");
    assert.ok(await page.isDisabled("#frSave"));
    await page.click("#frReset");
    assert.ok(await page.isEnabled("#frSave"));
    await page.click("#frSave");
    await page.getByText("Шаблон: Отчёт",{exact:true}).first().waitFor();
    await page.click('label:has(#blindReview) .track');
    await page.waitForFunction(()=>window.BlindReview.active() && document.querySelector(".item-title")?.textContent.includes("Студент"));
    await hidden("#view");
    const id = await page.locator("tr.row").first().getAttribute("data-id");
    const alias = await page.evaluate(id=>BlindReview.label(id), id);
    await page.fill("#wq",alias);
    await page.waitForFunction(()=>document.querySelectorAll("tr.row").length===1);
    await hidden("#view");
    await page.fill("#wq","");
    await page.waitForFunction(()=>document.querySelectorAll("tr.row").length===2);
    await go("check");
    await hidden("#queue");
    await page.click("#runBtn");
    await page.waitForFunction(()=>document.querySelector("[data-safety-go]") || S.run.running || works().some(w=>w.outcome.status==="done"));
    if (await page.locator("[data-safety-go]").isVisible()) {
      await hidden(".modal-veil.on .modal-body");
      await page.click("[data-safety-go]");
    }
    await page.waitForFunction(()=>works().every(w=>w.outcome.status==="done"),null,{timeout:15000});
    assert.equal(prompts.filter(x=>x?.includes("четверть")).length,2);
    await hidden("#queue");
    await page.click('.q-item[data-id="'+id+'"] .q-name');
    await page.waitForSelector("#drawer.on #ovrSave");
    await hidden("#drawerBody");
    assert.ok(!await page.locator("#showPrompt").isVisible());
    assert.ok(!await page.locator("#openFile").isVisible());
    assert.match(await page.innerText("#drawerBody"),/82,5 из 100/);
    await page.click('#ovr [data-g="4"]');
    await page.click("#ovrSave");
    await page.waitForSelector("#drawer.on",{state:"detached"});
    await go("report");
    await page.waitForSelector(".report-table .row");
    await hidden("#repBody");
    assert.ok(!await page.locator("#toMoodle").isVisible());
    assert.ok(!await page.locator("#fbAll").isVisible());
    assert.equal(await page.evaluate(id=>BlindReview.label(id), id),alias);
    const getGrades = () => page.evaluate(async ()=>(await api("journal")).groups.find(g=>g.name==="Т-1").students.map(s=>[s.name, Object.values(s.cells).map(c=>c.grade)]));
    assert.deepEqual((await getGrades()).flatMap(x=>x[1]),[]);
    await page.click("#toJournal");
    await page.waitForFunction(()=>!BlindReview.active() && document.querySelector(".report-table")?.innerText.includes("Пробников"));
    assert.deepEqual((await getGrades()).flatMap(x=>x[1]),[]);
    await page.click("#toJournal");
    await page.waitForSelector("#toasts .toast:has-text('Записано в журнал')");
    const saved = await getGrades();
    assert.deepEqual(saved.map(x=>x[0]).sort(),names.sort());
    assert.deepEqual(saved.flatMap(x=>x[1]).sort(),[4,4.5]);
    assert.deepEqual(errors,[]);
    console.log("OK: свободная проверка, веса, слепая очередь, карточка, ручная оценка и запись по ФИО");
  } catch (e) {
    console.error(errors, page ? (await page.locator("body").innerText()).slice(-900) : "");
    throw e;
  } finally {
    await browser?.close();
    fake.close();
    if (svr.exitCode == null) { svr.kill(); await once(svr,"exit"); }
    fs.rmSync(dir,{recursive:true,force:true});
  }
})().catch(err=>{console.error(err); process.exitCode = 1;});
