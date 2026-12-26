// Только искусственная группа ИС-99 из ui_smoke.js и тестовая БД.
// Word/Excel создаёт само приложение, отдельного Office в CI не требуется.
const fs = require("node:fs"), os = require("node:os"), path = require("node:path");
const holdResponse = require("./hold_smoke_response");
const assert = require("node:assert/strict");
module.exports = async function batchSmoke(page) {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(),"pv-batch-"));
  const group = "ИС-99";
  const initial = await page.evaluate(() => ({count:S.state.works.length, group:S.addGroup, assignment:S.addAssignment}));
  const pick = async () => {
    page.once("dialog",dialog=>dialog.accept(temp));
    await page.click('[data-pick="works"][data-dir="1"]');
    await page.waitForSelector("#batchApply");
  };
  try {
    fs.writeFileSync(path.join(temp,"База.accdb"), require("./access_fixture")());
    await page.evaluate(async ({doc,sheet,group})=>{
      await api("journal_export",{group,format:"docx",path:doc});
      await api("journal_export",{group,format:"xlsx",path:sheet});
    },{doc:path.join(temp,"Отчёт.docx"),sheet:path.join(temp,"Расчёт.xlsx"),group});
    await page.click('[data-view="works"]');
    await page.selectOption("#addGroup",group);
    await page.selectOption("#addAssignment","__free");
    await pick();
    assert.equal(await page.locator("#batchFiles tr").count(),3);
    assert.equal(await page.evaluate(async()=>(await api("state")).works.length),initial.count);
    await page.click("#batchCancel");
    await page.waitForSelector("#batchApply",{state:"detached"});
    assert.equal(await page.evaluate(async()=>(await api("state")).works.length),initial.count);
    await pick();
    await page.check("#batchUncertain");
    assert.ok(await page.locator("#batchFiles tr").count()>0);
    await page.uncheck("#batchUncertain");
    for (const field of await page.locator('#batchFiles [data-b="student"]').all()) await field.fill("Лесовикова Марфа");
    await page.check("#batchAll");
    await page.click("#batchLink");
    assert.match(await page.innerText("#batchCount"),/Работ: 1/);
    await page.check("#batchAll");
    await page.click("#batchSplit");
    assert.match(await page.innerText("#batchCount"),/Работ: 3/);
    await page.check("#batchAll");
    await page.click("#batchLink");
    const releaseImport = await holdResponse(page, "#batchApply", "operation_apply");
    await page.locator("#actionStatus.show").filter({hasText:"Добавляю выбранные работы"}).waitFor();
    await releaseImport();
    await page.locator("#actionStatus.show").filter({hasText:"Добавляю выбранные работы"}).waitFor({state:"detached"});
    await page.waitForFunction(count=>S.state.works.length===count+1,initial.count);
    const work=await page.evaluate(async dir=>{
      const w=S.state.works.find(x=>x.path.startsWith(dir));
      return api("work",{id:w.id});
    },temp);
    assert.equal(work.student,"Лесовикова Марфа");
    assert.equal(work.source_paths.length,2);
    assert.ok(work.path.endsWith(".docx") && work.text.includes("Microsoft Access") && work.text.includes("Лист «"));
    await page.click(`tr.row[data-id="${work.id}"] .item-title`);
    const attachment=page.locator("#drawerBody [data-review-file]").filter({hasText:"База.accdb"});
    await attachment.click();
    await page.waitForSelector('#wkReader [data-db-tab="3"]');
    await page.click("#drawerClose");
    await page.click("#setBtn");
    await page.locator("#batchHistory .bk-row").filter({hasText:"Импорт работ"}).first().locator("button").click();
    await page.click('.ask-veil [data-a="1"]');
    await page.waitForFunction(count=>S.state.works.length===count,initial.count);
    assert.equal(fs.readdirSync(temp).length,3);
  } finally {
    await page.evaluate(async ({dir,initial})=>{
      const leftover=(await api("state")).works.find(w=>w.path.startsWith(dir));
      if (leftover) S.state=await api("remove",{kind:"works",id:leftover.id});
      S.addGroup=initial.group;S.addAssignment=initial.assignment;
      closeDrawer();
    },{dir:temp,initial});
    fs.rmSync(temp,{force:true,recursive:true});
  }
};
