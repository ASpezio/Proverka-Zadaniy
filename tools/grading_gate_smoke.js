// Из корня: cargo build --release --manifest-path tools/devserver/Cargo.toml
// node tools/grading_gate_smoke.js. Только синтетическая группа и локальные ответы.
"use strict";
const {chromium} = require("playwright");
const {once} = require("node:events");
const assert = require("node:assert/strict");
const http = require("node:http");
const os = require("node:os");
const fs = require("node:fs");
const path = require("node:path");

(async () => {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), "pv-gate-"));
  const names = ["Лесовиков Мирон","Пробников Макар","Ягодкина Ева","Образцова Злата","Хвостиков Артём"];
  const files = names.map((name,i) => {
    const file = path.join(temp,name+".txt");
    fs.writeFileSync(file, "Пример №"+(i+1)+". В работе: 10 + 3 = 13.");
    return file;
  });
  const errors = [], calls = [];
  const fake = http.createServer(async (req,res) => {
    res.setHeader("Content-Type","application/json");
    res.setHeader("Connection","close");
    if (req.method !== "POST") return res.end('{"data":[]}');
    let body = "";
    req.setEncoding("utf8");
    for await (const chunk of req) body += chunk;
    const {model,messages} = JSON.parse(body);
    const example = /Пример №(\d)/u.exec(JSON.stringify(messages))?.[1];
    calls.push([model,example]);
    const result = {grade:5,completeness:100,summary:"Вычисление проверено.",tasks:[{n:"1",status:"верно",comment:"Проверено"}],
      ai_detected:false,ai_confidence:0,ai_evidence:[],errors:[],rubric:[],variant:""};
    if (model === "review") {
      if (example === "2") Object.assign(result,{grade:3,errors:[{description:"Проверьте расчёт",quote:"10 + 3 = 13",deduction:2}]});
      if (example === "3") result.grade = "не знаю";
      if (example === "4") delete result.completeness;
    }
    if (example === "5") Object.assign(result,{grade:4,errors:[{description:"Ошибка",quote:"10 + 3 = 14",deduction:1}]});
    res.end(JSON.stringify({choices:[{finish_reason:"stop", message:{role:"assistant",content:JSON.stringify(result)}}]}));
  });
  const {server,close}=require("./audit_smoke_server")();
  let browser;
  try {
    fake.listen(0,"127.0.0.1");
    await once(fake,"listening");
    const {base,api} = await server(temp);
    const providers = [{id:"test",kind:"openai",name:"Тест",model:"primary",base_url:"http://127.0.0.1:"+fake.address().port+"/v1",retries:0}];
    await api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},providers,active_provider:"test",sound:false,animations:false,
      journal_auto:true,cache_results:false,concurrency:1,double_check:{enabled:true,provider:"test",model:"review",policy:"avg",when:"all"}}});
    const group="Т-1";
    const params={group,names};
    const plan=await api("operation_preview",{target:"journal_roster",params});
    await api("operation_apply",{target:"journal_roster",params,revision:plan.revision});
    await api("add_paths",{kind:"works",paths:files,group,free_check:true});
    const grades = async () => (await api("journal")).groups.find(g => g.name === group).students
      .flatMap(s => Object.values(s.cells).map(c => [s.name, c.grade])).sort();
    browser = await chromium.launch({executablePath:process.env.CHROMIUM || process.env.PV_CHROMIUM || undefined});
    const page = await browser.newPage({viewport:{width:1250,height:850},reducedMotion:"reduce"});
    page.setDefaultTimeout(15000);
    page.on("pageerror",e=>errors.push(e.message));
    await page.goto(base);
    await page.click('[data-view="check"]');
    await page.click("#runBtn");
    await page.waitForFunction(()=>!S.run.running && works().length===5 && works().every(w=>w.outcome.status==="done"));
    assert.equal(calls.length,10);
    const works = (await api("state")).works;
    const byName = name => works.find(w=>w.name===name+".txt");
    assert.deepEqual(names.map(n=>byName(n).outcome.manual_review),[false,true,true,true,true]);
    assert.deepEqual(names.map(n=>byName(n).outcome.grade),[5,4,5,5,5]);
    assert.deepEqual(await grades(),[[names[0],5]]);
    const id=byName(names[1]).id;
    const item=page.locator('.q-item[data-id="'+id+'"]');
    await item.locator(".chip.look:has-text('На ручную проверку')").waitFor();
    await item.locator(".q-name").click();
    await page.waitForSelector("#drawer.on #ovrSave");
    assert.match(await page.innerText("#drawerBody"),/На ручную проверку/);
    await page.click('#ovr [data-g="4"]');
    await page.click("#ovrSave");
    await page.waitForSelector("#drawer.on",{state:"detached"});
    await page.click('[data-view="report"]');
    await page.waitForSelector(".report-table .row");
    assert.equal(await page.locator(".report-table .chip.look:has-text('На ручную проверку')").count(),3);
    await page.click("#toJournal");
    await page.waitForFunction(async()=> (await api("journal")).groups.find(g=>g.name==="Т-1").students
      .flatMap(s=>Object.values(s.cells)).length===2);
    assert.deepEqual(await grades(),[[names[0],5],[names[1],4]].sort());
    assert.deepEqual(errors,[]);
    console.log("OK: 5 работ, в журнале одна согласованная и одна после решения преподавателя; три спорные пропущены.");
  } finally {
    await browser?.close();
    await close();
    fake.closeAllConnections();
    fake.close();
    fs.rmSync(temp,{recursive:true,force:true});
  }
})().catch(e=>{console.error(e);process.exitCode=1;});
