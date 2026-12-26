// Три одноимённые темы и независимые оценки в настоящем журнале.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const {chromium} = require("playwright");

(async () => {
  const data = fs.mkdtempSync(path.join(os.tmpdir(), "pv-scoped-topics-"));
  const servers = require("./audit_smoke_server")();
  let browser;
  try {
    const {api,base} = await servers.server(data);
    const group = "Группа теста", student = "Примерова Анна", first = "1 семестр", second = "2 семестр";
    await api("set_settings", {settings:{onboarded:true, updates:{mode:"manual"}, animations:false}});
    const params = {group,names:[student]};
    const plan = await api("operation_preview", {target:"journal_roster",params});
    await api("operation_apply", {target:"journal_roster",params,revision:plan.revision});
    await api("journal_topic", {group,code:"ПР1",topic:{kind:"work",subject:"Excel",semester:first}});
    await api("journal_set", {group,student,code:"ПР1",grade:5});

    browser = await chromium.launch();
    const page = await browser.newPage({viewport:{width:1250,height:850},reducedMotion:"reduce"});
    page.setDefaultTimeout(10000);
    const errors = [];
    page.on("pageerror", e => errors.push(e.message));
    await page.goto(base);
    await page.locator('[data-view="journal"]').click();
    await page.locator('#jTopics').waitFor();
    async function add(subject, semester) {
      await page.locator("#jTopics").click();
      await page.locator("#tpsNew").click();
      await page.locator("#tpCode").fill("ПР1");
      await page.locator("#tpSubj").fill(subject);
      await page.locator("#tpSem").fill(semester);
      await page.locator("#tpSave").click();
      await page.locator("#drawer.on").waitFor({state:"detached"});
    }
    await add("Excel", second);
    await add("Access", first);
    const labels = await page.locator('th[data-topic] .th-code').allTextContents();
    assert.deepEqual(labels, ["ПР1","ПР1","ПР1"]);
    const topic = (subject,term) => page.locator('th[data-topic]').filter({hasText:subject+" · "+term});
    async function setGrade(subject,term,value) {
      const code = await topic(subject,term).getAttribute("data-topic");
      await page.locator(`.jt td[data-c="${code}"][data-s="${student}"]`).click();
      await page.locator("#jc").locator(`[data-g="${value}"]`).click();
      await page.locator("#jcSave").click();
      await page.locator("#drawer.on").waitFor({state:"detached"});
      return code;
    }
    const b = await setGrade("Excel",second,4);
    const c = await setGrade("Access",first,3);
    assert.equal(new Set(["ПР1",b,c]).size,3);
    const current = async () => (await api("journal")).groups.find(g=>g.name===group).students[0].cells;
    for (const [k,v] of [["ПР1",5],[b,4],[c,3]]) assert.equal((await current())[k].grade,v);
    await page.locator("#jfSub").selectOption("Access");
    await page.waitForFunction(c => document.querySelectorAll("th[data-topic]").length===1
      && document.querySelector("th[data-topic]")?.dataset.topic===c,c);
    assert.equal(await page.locator('th[data-topic] .th-code').textContent(),"ПР1");

    // Заголовок периода определяет семестр. Без него три одноимённые темы
    // неоднозначны: уточняем предмет и семестр прямо у столбца.
    const file = path.join(data,"Оценки.xlsx");
    const exp = {group,format:"xlsx",path:file,parts:["grades"],f_subject:"Excel",f_semester:second};
    const preview = await api("journal_preview",exp);
    await api("journal_export",{...exp,snapshot:preview.snapshot});
    await api("journal_set",{group,student,code:b,grade:2});
    await page.locator("#jfReset").click();
    await page.waitForFunction(()=>document.querySelectorAll("th[data-topic]").length===3);
    page.once("dialog", dialog => dialog.accept(file));
    await page.locator("#jImp").click();
    const term = page.locator("[data-ji-sem]").first();
    await term.waitFor();
    assert.equal(await term.inputValue(),second);
    await term.selectOption("");
    await page.locator("#jiBody").getByText(/неоднозначна/).waitFor();
    assert.ok(await page.locator("#jiOk").isDisabled());
    await page.locator("#jiSubject").selectOption("Excel");
    await term.selectOption(second);
    const applied = page.waitForResponse(r => r.url().endsWith("/api/operation_apply")
      && r.request().postDataJSON().target === "journal_import_xlsx");
    await page.locator("#jiOk").click();
    await page.locator('.ask-veil.on [data-a="1"]').click();
    const result = await (await applied).json();
    assert.ok(result.imported?.groups.some(g => g.changed === 1), JSON.stringify(result.imported || result));
    await page.locator("#jiOk").waitFor({state:"detached"});
    for (const [k,v] of [["ПР1",5],[b,4],[c,3]]) assert.equal((await current())[k].grade,v);
    // Two real filter changes: the older Excel read completes after the Access read.
    // Wait for the original onchange to finish, not a timing-dependent sleep.
    await page.evaluate(() => {
      const field = document.querySelector("#jfSub"), change = field.onchange;
      field.onchange = async function(event) {
        const value = this.value;
        try { await change.call(this,event); }
        finally { document.documentElement.dataset.completedSubject = value; }
      };
    });
    let release;
    const gate = new Promise(resolve => {release=resolve;});
    await page.route("**/api/journal", async route => {
      const result = await route.fetch();
      if (route.request().postDataJSON().f_subject === "Excel") await gate;
      await route.fulfill({response:result});
    });
    try {
      const pending = page.waitForRequest(r => r.url().endsWith("/api/journal") && r.postDataJSON().f_subject === "Excel");
      await page.locator("#jfSub").selectOption("Excel");
      await pending;
      await page.locator("#jfSub").selectOption("Access");
      await page.waitForFunction(()=>document.documentElement.dataset.completedSubject === "Access");
    } finally { release(); }
    await page.waitForFunction(()=>document.documentElement.dataset.completedSubject === "Excel");
    assert.equal(await page.locator("#jfSub").inputValue(),"Access");
    assert.deepEqual(await page.locator("th[data-topic]").evaluateAll(th=>th.map(x=>x.dataset.topic)),[c]);
    assert.deepEqual(errors,[]);
    console.log("OK: три «ПР1» в журнале, отдельные оценки, фильтр и импорт Excel в выбранный столбец.");
  } finally {
    await browser?.close();
    await servers.close();
    fs.rmSync(data,{recursive:true,force:true});
  }
})().catch(e=>{ console.error(e); process.exitCode=1; });
