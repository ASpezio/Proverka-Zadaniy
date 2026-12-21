"use strict";
// Real journal, synthetic grades, no writes to the live user profile.
const assert = require("node:assert/strict"), fs = require("node:fs"), os = require("node:os"), path = require("node:path");
const { chromium } = require("playwright");
const servers = require("./audit_smoke_server")();
(async () => {
  const temp=fs.mkdtempSync(path.join(os.tmpdir(),"journal-averages-"));
  const browser=await chromium.launch();
  try {
    const {api,base}=await servers.server(temp);
    await api("set_settings",{settings:{onboarded:true}});
    const group="Учебная группа", student="Учебный Студент";
    for(const [semester,code,kind,grade] of [["А","ПР1","work",5],["А","Т1","test",5],
      ["Б","ПР2","work",3],["Б","ПР3","work",3],["Б","Т2","test",2],["В","Вне выборки","work",2]]) {
      await api("journal_topic",{group,code,topic:{semester,kind}});
      await api("journal_set",{group,code,student,grade});
    }
    const page=await browser.newPage({viewport:{width:1250,height:840},reducedMotion:"reduce"});
    const errors=[];page.on("pageerror", e=>errors.push(String(e)));
    await page.goto(base); await page.click('[data-view="journal"]'); await page.click("#jfAverages");
    await page.selectOption("#jeGroup",group);
    const head=".jp-grid tbody:first-of-type", grid=page.locator(head);
    for(const [mode,header,value] of [
      ["one","Средний по работам и тестам","5,00"], ["pooled","Средний по работам и тестам","3,60"],
      ["split","Средний по работам и тестам","5,00"], ["joined","За выбранные семестры: Средний по работам","3,67"],
      ["template_total","За выбранные семестры: Средний по тестам","3,50"]]) {
      await page.selectOption("#jeSemMode",mode);
      if(mode==="one") await page.selectOption("#jeOne","А");
      else { for(const term of ["А","Б"]) await page.locator(`[data-jsem="${term}"]`).check();
        await page.locator('[data-jsem="В"]').uncheck(); }
      await page.click("#jePreview");
      await grid.getByText(header,{exact:true}).first().waitFor();
      const cell=grid.locator(`td[data-cell*=" · ${header}: "]`).first();
      assert.equal(await cell.textContent(),value,mode);
      assert.equal(await page.locator(".jp-grid").getByText("Вне выборки",{exact:true}).count(),0);
      if(mode==="split") assert.equal(await page.locator(".jp-grid tbody").count(),2);
      if(mode==="template_total") assert.equal(await grid.getByText("Итого за выбранные семестры",{exact:true}).count(),1);
      await page.click("#jpOptions");
    }
    assert.deepEqual(errors,[]);
    console.log("OK: gradebook shortcut, all four scopes, pooled categories, template with year totals and no unrelated period.");
  } finally {await browser.close();await servers.close();fs.rmSync(temp,{recursive:true,force:true});}
})().catch(e=>{console.error(e);process.exitCode=1;});
