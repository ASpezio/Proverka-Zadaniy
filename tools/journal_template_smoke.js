"use strict";
// Real UI → preview → Save As; generated people/grades only.
const assert = require("node:assert/strict");
const fs = require("node:fs"), os = require("node:os"), path = require("node:path");
const { chromium } = require("playwright");
const servers = require("./audit_smoke_server")();

(async () => {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(),"journal-template-")), out = path.join(temp,"семестры.xlsx");
  const browser = await chromium.launch({headless:true});
  try {
    const data = path.join(temp,"data"); fs.mkdirSync(data);
    const { api, base } = await servers.server(data);
    const group="Учебная группа", subject="Дисциплина", student="Учебный Студент";
    const terms=["1 семестр 2026/27","2 семестр 2026/27"];
    await api("set_settings",{settings:{onboarded:true,attestation_rules:{[subject]:{
      kind:"credit",academic_year:"2026/2027",test_min:2.5,test_requirement:"always",
      semesters:terms.map((semester,i)=>({semester,test_code:"И"+(i+1)}))
    }}}});
    for (const [i,semester] of terms.entries()) for(const [code,kind,grade] of [
      ["Задача "+(i+1),"work",4],["И"+(i+1),"exam",i ? 2 : 5]
    ]) {
      await api("journal_topic",{group,code,topic:{subject,semester,kind}});
      await api("journal_set",{group,student,code,grade});
    }
    const page=await browser.newPage({viewport:{width:1280,height:800},reducedMotion:"reduce"});
    const errors=[]; page.on("pageerror",e=>errors.push(String(e)));
    await page.goto(base);
    await page.click('[data-view="journal"]');
    await page.click('[data-jexp="xlsx"]');
    await page.selectOption("#jeGroup",group);
    await page.selectOption("#jeSemMode","template");
    const boxes=page.locator("[data-jsem]");
    await boxes.nth(1).uncheck(); await page.click("#jePreview");
    const grid=page.locator(".jp-grid");
    await grid.getByText("1 семестр 2026/2027",{exact:true}).waitFor();
    assert.equal(await grid.getByText("2 семестр 2026/2027",{exact:true}).count(),0);
    await page.click("#jpOptions"); await boxes.nth(1).check(); await page.click("#jePreview");
    await grid.getByText("2 семестр 2026/2027",{exact:true}).waitFor();
    assert.equal(await grid.locator("tbody").first().locator("tr").first().locator("td.jp-semester").count(),2);
    assert.deepEqual(await grid.locator('td[data-cell*="Зачёт за семестр"]').allTextContents(),["+","-"]);
    page.once("dialog", dialog=>dialog.accept(out));
    await Promise.all([page.waitForResponse(r=>r.url().endsWith("/api/journal_export") && r.ok()),page.click('[data-save-layout="xlsx"]')]);
    assert.ok(fs.statSync(out).size>3000);
    assert.deepEqual(errors,[]);
    console.log("OK: 1/2 semester choices, horizontal bands, real marks and XLSX saved from preview");
  } finally { await browser.close(); await servers.close(); fs.rmSync(temp,{recursive:true,force:true}); }
})().catch(e=>{ console.error(e);process.exitCode=1;});
