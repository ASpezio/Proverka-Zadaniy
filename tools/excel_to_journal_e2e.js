"use strict";
// One isolated teacher workflow. The only substitute is the inference endpoint.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const http = require("node:http");
const os = require("node:os");
const path = require("node:path");
const { execFileSync } = require("node:child_process");
const { once } = require("node:events");
const { chromium } = require("playwright");

(async () => {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), "pv-excel-to-journal-"));
  const file = path.join(temp, "Кедров Тихон.xlsx");
  const servers = require("./audit_smoke_server")();
  const calls = [];
  const inference = http.createServer(async (req, res) => {
    res.setHeader("Content-Type", "application/json");
    if (req.method !== "POST") return res.end('{"data":[]}');
    let body = "";
    for await (const chunk of req) body += chunk;
    calls.push(JSON.parse(body));
    const result = {grade:5,completeness:100,summary:"Итог 1080 подтверждён.",tasks:[{n:"1",status:"верно",comment:"Расчёт выполнен"}],
      ai_detected:false,ai_confidence:0,ai_evidence:[],errors:[],rubric:[],variant:""};
    res.end(JSON.stringify({choices:[{finish_reason:"stop",message:{role:"assistant",content:JSON.stringify(result)}}]}));
  });
  let browser, step = "подготовка";
  try {
    execFileSync(process.env.PYTHON || (process.platform === "win32" ? "python" : "python3"), ["tools/quality/make_workbook.py", file]);
    inference.listen(0,"127.0.0.1"); await once(inference,"listening");
    const {api,base} = await servers.server(path.join(temp,"profile"));
    const group = "Учебная Э-1", student = "Кедров Тихон";
    const startup = (await api("backups")).list[0];
    assert.equal(startup.works, 0, "исходная ежедневная копия должна предшествовать импорту");
    // Make the initial default UTC+5 date and the browser date deliberately differ.
    // CI can start just before midnight; newest calendar day then isn't the manual snapshot.
    const now = Date.now(), day = offset => new Date(now + offset * 3600000).toISOString().slice(0,10);
    const timezoneId = day(-12) !== day(5) ? "Etc/GMT+12" : "Pacific/Kiritimati";
    // Seed only settings and a fictional roster. Import, grading, transfer and restore use UI controls.
    await api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},providers:[{id:"fixture",kind:"openai",name:"Тестовый локальный",model:"fixture",base_url:"http://127.0.0.1:"+inference.address().port+"/v1",retries:0}],active_provider:"fixture",journal_auto:false,cache_results:false,concurrency:1,sound:false,animations:false}});
    const params={group,names:[student]};
    const plan=await api("operation_preview",{target:"journal_roster",params});
    await api("operation_apply",{target:"journal_roster",params,revision:plan.revision});
    const grades=async()=>{
      const journal=await api("journal");
      const roster=journal.groups.find(g=>g.name===group);
      assert.ok(roster, "группа должна сохраниться после восстановления");
      const person=roster.students.find(s=>s.name===student);
      assert.ok(person, "студент должен сохраниться после восстановления");
      return Object.values(person.cells).map(c=>c.grade);
    };
    browser=await chromium.launch();
    const page=await browser.newPage({viewport:{width:1250,height:850},reducedMotion:"reduce",timezoneId});
    page.setDefaultTimeout(20000);
    const errors=[];page.on("pageerror",e=>errors.push(e.message));
    await page.goto(base);
    step="импорт XLSX";
    await page.locator('[data-view="works"]').click();
    await page.selectOption("#addGroup", group);
    await page.selectOption("#addAssignment","__free");
    page.once("dialog", d=>d.accept(file));
    const imported=page.waitForResponse(r=>r.url().endsWith("/api/add_paths") && r.ok());
    await page.click('[data-pick="works"][data-dir="0"]'); await imported;
    const added=(await api("state")).works;
    assert.equal(added.length,1); assert.equal(added[0].student,student);
    step="проверка через модель";
    await page.locator('[data-view="check"]').click();
    await page.click("#runBtn");
    const end=Date.now()+30000;
    let work, running;
    do {
      const state=await api("state"); work=state.works[0]; running=state.running;
      if (work?.outcome.status==="done" && !running) break;
      await new Promise(resolve=>setTimeout(resolve,100));
    } while (Date.now()<end);
    assert.equal(work?.outcome.status,"done");
    assert.equal(running,false,"проверка и её фоновое сохранение должны завершиться");
    assert.equal(work.outcome.grade,5);
    assert.ok(calls.some(c=>JSON.stringify(c.messages).includes("Учебная корзина") && JSON.stringify(c.messages).includes("1080")), "модель должна получить материал именно из XLSX");
    assert.deepEqual(await grades(),[]);
    step="контрольная копия до переноса";
    await page.click("#setBtn");
    const backup=page.waitForResponse(r=>r.url().endsWith("/api/backup_now") && r.ok());
    await page.click("#bkNow");
    const saved=await (await backup).json();
    assert.ok(!saved.error, JSON.stringify(saved));
    const candidates=saved.list.filter(b=>!b.error && b.works===1 && b.journal===0);
    assert.equal(candidates.length,1,"найти именно копию после проверки, а не пустую копию запуска");
    const snapshot=candidates[0];
    assert.notEqual(snapshot.name,startup.name,"тест должен охватывать разницу календарной даты");
    await page.click("#pgOk");
    await page.keyboard.press("Escape");
    step="перенос оценки";
    await page.locator('[data-view="report"]').click();
    const transfer=page.waitForResponse(r=>r.url().endsWith("/api/journal_add") && r.ok());
    await page.click("#toJournal"); await transfer;
    assert.deepEqual(await grades(),[5]);
    step="откат из настроек";
    await page.click("#setBtn");await page.locator(`#bkList [data-bk="${snapshot.name}"]`).click();
    const restore=page.waitForResponse(r=>r.url().endsWith("/api/backup_restore") && r.ok());
    await page.locator('.ask-veil.on [data-a="1"]').click();
    const restored=await (await restore).json();
    assert.ok(!restored.error, JSON.stringify(restored));
    assert.equal(restored.works[0]?.outcome.grade,5,"восстановлена копия с результатом проверки");
    await page.reload();
    assert.deepEqual(await grades(),[]);
    assert.equal((await api("state")).works[0]?.outcome.grade,5,"откат не должен удалить ранее выполненную проверку");
    assert.deepEqual(errors,[]);
    console.log("OK: импорт XLSX → чтение содержимого локальной моделью → ведомость → журнал → восстановление из снимка; исходная проверка сохранена.");
  } catch(e) {console.error("Этап: "+step);throw e;}
  finally {await browser?.close();await servers.close();inference.closeAllConnections();inference.close();fs.rmSync(temp,{recursive:true,force:true});}
})().catch(err=>{console.error(err);process.exitCode=1;});
