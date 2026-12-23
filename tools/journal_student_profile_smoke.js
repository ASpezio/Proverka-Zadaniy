// Synthetic journal only. Use the actual journal window, filters and chart.
"use strict";
const assert = require("node:assert/strict"), fs = require("node:fs"), os = require("node:os"), path = require("node:path");
const { chromium } = require("playwright");
(async () => {
  const temp=fs.mkdtempSync(path.join(os.tmpdir(),"pv-student-profile-")), servers=require("./audit_smoke_server")();
  let browser;
  try {
    const {api,base}=await servers.server(path.join(temp,"profile"));
    const pupil="Пример Один", peer="Пример Два", third="Пример Три", group="А-демо", other="Б-демо";
    await api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},sound:false,animations:false}});
    for (const g of [group,other]) {
      const params={group:g,names:[pupil,peer,third]};
      const plan=await api("operation_preview",{target:"journal_roster",params});
      await api("operation_apply",{target:"journal_roster",params,revision:plan.revision});
    }
    const add=(g,code,semester,kind)=>api("journal_topic",{group:g,code,topic:{title:code,semester,kind}});
    const grade=(g,code,student,n)=>api("journal_set",{group:g,student,code,grade:n});
    await add(group,"ПР1","I","work"); await add(group,"ПР2","I","work"); await add(group,"Т1","II","test");
    await add(other,"ПР1","I","work");
    await grade(group,"ПР1",pupil,5); await grade(group,"ПР1",peer,3);
    await grade(group,"ПР2",pupil,0); await grade(group,"ПР2",peer,2); await grade(group,"ПР2",third,4);
    await grade(group,"Т1",pupil,4); await grade(other,"ПР1",pupil,2); await grade(other,"ПР1",peer,5);
    browser=await chromium.launch();
    const page=await browser.newPage({viewport:{width:1120,height:800},reducedMotion:"reduce"}), errors=[];
    page.on("pageerror",e=>errors.push(e.message)); page.setDefaultTimeout(7500);
    await page.goto(base); await page.locator('[data-view="journal"]').click(); await page.click("#jAn");
    await page.selectOption("#jsGroup",group);
    const person=page.locator("[data-ji-student]"), topic=page.locator("[data-ji-topic]"), rows=page.locator("[data-ji-profile-result] tbody tr");
    const cells=async r=>r.locator("td").allTextContents();
    await person.selectOption(pupil); assert.equal(await rows.count(),3);
    await topic.selectOption("ПР1"); assert.deepEqual(await cells(rows.first()),["5","3","1 из 2"]);
    await topic.selectOption("ПР2"); assert.deepEqual(await cells(rows.first()),["—","3","2 из 2"]);
    await page.selectOption("#jsSem","II");
    await page.locator("[data-ji-profile-result] tbody th").filter({hasText:"Т1"}).waitFor();
    assert.equal(await rows.count(),1); assert.equal(await topic.inputValue(),"");
    assert.deepEqual(await cells(rows.first()),["4","—","0 из 2"]);
    await page.selectOption("#jsSem",""); await topic.locator('option[value="ПР1"]').waitFor({state:"attached"});
    await page.selectOption("#jsGroup",other); assert.equal(await person.inputValue(),"");
    await person.selectOption(pupil); assert.deepEqual(await cells(rows.first()),["2","5","1 из 2"]);
    await page.selectOption("#jsGroup","__all"); assert.equal(await person.count(),0); assert.deepEqual(errors,[]);
    console.log("Персональный график: студент, группа, тема, семестр; пропуски и возвраты не подменены двойкой.");
  } finally { if(browser) await browser.close(); await servers.close(); fs.rmSync(temp,{recursive:true,force:true}); }
})().catch(e=>{ console.error(e);process.exitCode=1; });
