"use strict";
// Synthetic plan; gradebook, schedule preview, editor and office roundtrip use the real API.
const assert = require("node:assert/strict");
const fs = require("node:fs"), os = require("node:os"), path = require("node:path");
const { chromium } = require("playwright");
(async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "pv-section-"));
  const srv = require("./audit_smoke_server")(); let browser;
  try {
    const { api, base } = await srv.server(dir);
    await api("set_settings", { settings: { onboarded: true, updates: { mode: "manual" } } });
    const group = "Учебная группа";
    const params = { group, names: ["Студент 01"] };
    const plan = await api("operation_preview", { target: "journal_roster", params });
    await api("operation_apply", { target: "journal_roster", params, revision: plan.revision });
    const seed = { title:"График", head:["График","2 семестр 2026/2027"], parts:[group], rows:[1,2,3].map(n => ({
      date:`2027-02-0${n}`, kind:"Практика", nums:String(n), topic:`ПР ${n}. Тема ${n}`, hours:"3", part:0,
    })) };
    browser = await chromium.launch();
    const page = await browser.newPage({ viewport:{width:1360,height:910},reducedMotion:"reduce" });
    page.setDefaultTimeout(7500);
    const errors = []; page.on("pageerror", e => errors.push(e.message));
    await page.goto(base);
    await page.evaluate(seed => localStorage.setItem("schedDraft", JSON.stringify(seed)), seed);
    await page.locator('[data-view="journal"]').click();
    await page.locator("#jSched").click();
    await page.locator('#scTabs [data-t="create"]').click();
    async function setSection(index, text) {
      await page.locator(`[data-ed-section="${index}"]`).click();
      await page.locator("#atIn").fill(text); await page.locator("#atOk").click(); await page.locator("#atIn").waitFor({state:"detached"});
    }
    await setSection(0, "Раздел 1. Данные"); await setSection(2, "Раздел 2. Связи");
    assert.deepEqual(await page.locator(".sc-ed tr.sc-section th").allTextContents(), ["Раздел 1. Данные", "Раздел 2. Связи"]);
    await page.locator("#edAutoBox summary").click();
    assert.match(await page.locator("#edAutoList").inputValue(), /Раздел 1. Данные\nПР 1\./);
    await page.locator("#edAutoMode").selectOption("one");
    await page.locator("#edAutoGo").click();
    const draft = await page.evaluate(() => JSON.parse(localStorage.getItem("schedDraft")));
    assert.deepEqual(draft.rows.map(x=>x.section), ["Раздел 1. Данные", "Раздел 1. Данные", "Раздел 2. Связи"]);
    for (const fmt of ["docx","xlsx"]) {
      const file = path.join(dir,`plan.${fmt}`);
      await api("schedule_export",{sched:draft,format:fmt,path:file});
      const back = await api("schedule_plan",{group,path:file});
      assert.deepEqual(back.sched.rows.map(r=>[r.date,r.nums,r.section]), draft.rows.map(r=>[r.date,r.nums,r.section]));
    }
    await page.locator("#edToLoad").click();
    await page.locator(".sc-plan tr.sc-section").first().waitFor();
    assert.equal(await page.locator(".sc-plan [data-pick]").count(),3);
    await page.locator("#scApply").click();
    await page.locator("#scApply").waitFor({state:"detached"});
    const rebuilt = await api("schedule_from_journal", {groups:[group]});
    assert.deepEqual(rebuilt.rows.map(x=>x.section),draft.rows.map(x=>x.section));
    assert.deepEqual(errors,[]);
    console.log("PASS schedule sections: split in editor, grouped preview and distribution, DOCX and XLSX, journal persistence");
  } finally { await browser?.close(); await srv.close(); fs.rmSync(dir,{recursive:true,force:true}); }
})().catch(err=>{console.error(err);process.exitCode=1;});
