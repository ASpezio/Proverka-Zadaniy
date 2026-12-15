// Проверка смены версии реального комплекта после перезапуска, без реальных работ и внешней модели.
"use strict";
const {chromium} = require("playwright");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

(async()=>{
  const temp=fs.mkdtempSync(path.join(os.tmpdir(),"pv-revision-"));
  const {server,close}=require("./audit_smoke_server")();
  let browser;
  try {
    const data=path.join(temp,"profile");
    const start=await server(data);
    const group="ТЕСТ-В", primary="Пробников Макар", other="Кедров Тихон";
    const note=(name,body)=>{const file=path.join(temp,name+".txt");fs.writeFileSync(file,body);return file;};
    const report=note(primary+" отчёт","Отчёт не изменяется.");
    const extra=note(primary+" расчёт","Ответ: 11.");
    const untouched=note(other,"Ответ: 23.");
    const params={group,names:[primary,other]};
    await start.api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},sound:false,animations:false}});
    const preview=await start.api("operation_preview",{target:"journal_roster",params});
    await start.api("operation_apply",{target:"journal_roster",params,revision:preview.revision});
    await start.api("add_paths",{kind:"works",paths:[report,extra,untouched],group,free_check:true});
    const before=(await start.api("state")).works;
    const [main, attachment, stable]=[report,extra,untouched].map(file=>before.find(w=>w.name===path.basename(file)).id);
    await start.api("merge_works",{ids:[main,attachment]});
    const savedSubmission = () => JSON.parse(fs.readFileSync(path.join(data,"session.json"),"utf8"))
      .works.find(w=>w.path===report);
    await start.api("set_override",{id:main,grade:4});
    await start.api("set_override",{id:stable,grade:5});
    assert.equal((await start.api("journal_add",{only_group:group})).added,2);
    const journal=async srv=> (await srv.api("journal")).groups.find(g=>g.name===group).students;
    const cells=(list,name)=>Object.values(list.find(s=>s.name===name).cells);
    assert.deepEqual(cells(await journal(start),primary).map(c=>c.grade),[4]);
    await start.stop();
    const durable=savedSubmission().submission_id;
    assert.ok(durable);

    const times=fs.statSync(extra);
    const edited="Ответ: 12.";
    assert.equal(Buffer.byteLength(edited),times.size);
    fs.writeFileSync(extra,edited);
    fs.utimesSync(extra,times.atime,times.mtime);
    const next=await server(data);
    const state=await next.api("state");
    const stale=state.works.find(w=>w.path===report);
    assert.ok(stale);
    assert.equal(stale.outcome.status,"pending");
    assert.equal(stale.outcome.final_grade,null);
    assert.equal(stale.stale_grade,true);
    assert.deepEqual(stale.prior_grades,[4]);
    assert.equal(savedSubmission().submission_id,durable);
    const snapshot=await journal(next);
    assert.deepEqual(cells(snapshot,other).map(c=>c.grade),[5]);
    assert.ok(cells(snapshot,primary).some(c=>c.stale_grade && c.grade==null && c.prior_grades.includes(4)));

    browser=await chromium.launch({executablePath:process.env.CHROMIUM || process.env.PV_CHROMIUM || undefined});
    const page=await browser.newPage({viewport:{width:1250,height:850},reducedMotion:"reduce"});
    page.setDefaultTimeout(15000);
    const errors=[];
    page.on("pageerror",error=>errors.push(error.message));
    await page.goto(next.base);
    await page.locator('[data-view="works"]').click();
    const row=page.locator('tr.row[data-id="'+stale.id+'"]');
    await row.locator(".revision-badge").waitFor();
    assert.match(await row.locator(".revision-badge").innerText(),/Оценка устарела/u);
    await row.locator(".revision-badge").click();
    await page.locator("#drawer .revision-notice").waitFor();
    assert.match(await page.locator("#drawer .revision-notice").innerText(),/Оценка устарела/u);
    await page.locator("#wdFresh").waitFor();
    assert.match(await page.locator("#drawer .revision-notice").innerText(),/Прежние оценки:\s*4/u);
    assert.deepEqual(errors,[]);
    console.log("OK: изменение одного вложения после перезапуска пометило только связанную оценку; старая оценка в истории.");
  } finally {
    await browser?.close();
    await close();
    fs.rmSync(temp,{recursive:true,force:true});
  }
})().catch(e=>{console.error(e);process.exitCode=1;});
