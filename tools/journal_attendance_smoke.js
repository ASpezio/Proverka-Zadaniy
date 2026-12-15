// Проверяет отработку между семестрами и её редактирование в реальном журнале.
"use strict";
const {chromium} = require("playwright");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

(async () => {
  const temp=fs.mkdtempSync(path.join(os.tmpdir(),"pv-attendance-"));
  const {server,close}=require("./audit_smoke_server")();
  let browser;
  try {
    const {api,base}=await server(temp);
    await api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},sound:false,animations:false}});
    const group="ТЕСТ-20",student="Примеров Ян",params={group,names:[student]};
    const plan=await api("operation_preview",{target:"journal_roster",params});
    await api("operation_apply",{target:"journal_roster",params,revision:plan.revision});
    const old="2025-11-11", next="2026-02-01", makeup="2026-02-02";
    for (const [date,mark] of [[old,"н"],[next,"н"],[makeup,"+"]]) {
      await api("journal_lesson",{group,date,note:date,makeup:date===makeup,for:date===makeup?old:""});
      await api("journal_marks",{group,marks:[{student,date,mark}]});
    }
    const groupOf=state=>state.groups.find(g=>g.name===group);
    assert.equal(groupOf(await api("journal")).students[0].att_pct,50);
    browser=await chromium.launch();
    const page=await browser.newPage({viewport:{width:1370,height:840},reducedMotion:"reduce"});
    page.setDefaultTimeout(9000);
    const errors=[];
    page.on("pageerror",error=>errors.push(error.message));
    await page.goto(base);
    await page.locator('[data-view="journal"]').click();
    await page.locator('#jMode [data-m="att"]').click();
    const select=async (term,pct)=>{
      await page.selectOption("#jfSem",term);
      await page.waitForFunction(([pct,term])=>document.querySelector('[data-t="pc"]')?.innerText.trim()===pct &&
        S.journal.filter.semester===term,[pct,term]);
    };
    await select("1 семестр 2025/26","100 %");
    await select("2 семестр 2025/26","0 %");
    await page.locator('[data-lesson="1"]').click();
    assert.equal(await page.inputValue("#leFor"),old);
    await page.fill("#leNote","Отработка для первого семестра");
    await page.click("#leOk");
    await page.locator("#leOk").waitFor({state:"detached"});
    assert.equal(groupOf(await api("journal")).lessons.find(l=>l.date===makeup).for,old);
    await select("1 семестр 2025/26","100 %");
    assert.deepEqual(errors,[]);
    console.log("OK: отработка относится к исходному занятию, в том числе после правки с фильтром семестра.");
  } finally {
    await browser?.close();
    await close();
    fs.rmSync(temp,{recursive:true,force:true});
  }
})().catch(error=>{console.error(error);process.exitCode=1;});
