// Проверяет окно «Экспорт» и восстановление в пустом профиле.
// Только синтетическая работа; Windows-диалоги заменяет обычный prompt devserver.
"use strict";
const {chromium} = require("playwright");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

function zipNames(bytes) {
  // ZIP приложения обычный (без комментария): имена берём из центрального каталога.
  const eocd = bytes.length - 22;
  assert.equal(bytes.readUInt32LE(eocd),0x06054b50);
  let p = bytes.readUInt32LE(eocd+16);
  const names=[];
  for (let i=0;i<bytes.readUInt16LE(eocd+10);i++) {
    assert.equal(bytes.readUInt32LE(p),0x02014b50);
    const n=bytes.readUInt16LE(p+28), fields=bytes.readUInt16LE(p+30)+bytes.readUInt16LE(p+32);
    names.push(bytes.toString("utf8",p+46,p+46+n));
    p+=46+n+fields;
  }
  return names;
}

async function smoke() {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), "pv-backup-"));
  const {server, close} = require("./audit_smoke_server")();
  let browser;
  try {
    const data = path.join(temp,"first");
    const {base,api} = await server(data);
    await api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},sound:false,animations:false}});
    const file = path.join(data,"Вымышленная работа.txt");
    const source = "Синтетический пример: 5 + 2 = 7.";
    fs.writeFileSync(file,source);
    const group="ТЕСТ-1", student="Пробников Макар", code="ПР 1";
    const params={group,names:[student]};
    const plan=await api("operation_preview",{target:"journal_roster",params});
    await api("operation_apply",{target:"journal_roster",params,revision:plan.revision});
    await api("journal_set",{group,student,code,grade:5,comment:"Синтетическая запись"});
    await api("add_paths",{kind:"works",paths:[file],group,free_check:true});
    assert.equal((await api("state")).works.length,1);
    browser = await chromium.launch({executablePath:process.env.CHROMIUM || process.env.PV_CHROMIUM || undefined});
    const page = await browser.newPage({viewport:{width:1250,height:850},reducedMotion:"reduce"});
    page.setDefaultTimeout(15000);
    const errors=[];
    page.on("pageerror",error=>errors.push(error.message));
    await page.goto(base);
    const exportProgress = page.locator(".pg-veil").filter({
      has: page.getByRole("heading",{name:"Выгрузка данных",exact:true,includeHidden:true}),
    });
    const activeExportProgress = exportProgress.and(page.locator(".on"));
    const save = async (filename,originals) => {
      await page.locator("#setBtn").click();
      await page.locator("#sExp").click();
      const dlg=page.locator(".modal-veil.on").filter({has:page.getByRole("heading",{name:"Экспорт",exact:true})});
      await dlg.locator('[data-part="files"]').setChecked(originals);
      page.once("dialog", dialog=>dialog.accept(filename));
      const result=page.waitForResponse(r=>r.url()===base+"/api/export_all");
      await dlg.getByRole("button",{name:"Сохранить файл…"}).click();
      const r=await result;
      return {ok:r.ok(),body:await r.json()};
    };
    const redacted=path.join(temp,"without.proverka");
    const complete=path.join(temp,"full.proverka");
    for (const [filename,want] of [[redacted,false],[complete,true]]) {
      const r = await save(filename,want);
      assert.ok(r.ok && !r.body.error,r.body.error);
      assert.equal(r.body.counts.files,want?1:0);
      assert.equal(zipNames(fs.readFileSync(filename)).some(name=>name.endsWith(path.basename(file))),want);
      await activeExportProgress.getByText(/^Готово за \d+ с$/u).waitFor();
      await activeExportProgress.getByText(filename,{exact:true}).waitFor();
      await activeExportProgress.getByRole("button",{name:"Закрыть",exact:true}).click();
      // Во время исчезновения старый диалог ещё в DOM.
      await exportProgress.waitFor({state:"detached"});
    }
    const clean = await server(path.join(temp,"second"));
    const imported = await clean.api("import_all",{path:complete,parts:{files:true}});
    assert.equal(imported.works.length,1);
    assert.ok(imported.works[0].path.startsWith(path.join(temp,"second")+path.sep));
    assert.equal(fs.readFileSync(imported.works[0].path,"utf8"),source);
    const entry = (await clean.api("journal")).groups.find(g=>g.name===group).students.find(s=>s.name===student);
    assert.equal(Object.values(entry.cells).find(c=>c.grade===5)?.comment,"Синтетическая запись");

    const journalOnly = await server(path.join(temp,"third"));
    await journalOnly.api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},sound:false,animations:false}});
    const receiver = await browser.newPage({viewport:{width:1250,height:850},reducedMotion:"reduce"});
    receiver.setDefaultTimeout(15000);
    receiver.on("pageerror",error=>errors.push(error.message));
    await receiver.goto(journalOnly.base);
    await receiver.locator("#setBtn").click();
    receiver.once("dialog", dialog=>dialog.accept(redacted));
    await receiver.locator("#sImp").click();
    await receiver.locator("#impGo").waitFor();
    assert.equal(await receiver.locator('[data-imp="session"]').inputValue(),"skip");
    const reduced=receiver.waitForResponse(r=>r.url()===journalOnly.base+"/api/import_all");
    await receiver.locator("#impGo").click();
    const response=await reduced;
    const reducedState=await response.json();
    assert.ok(response.ok() && !reducedState.error,reducedState.error);
    assert.deepEqual(reducedState.works,[]);
    const pasted=(await journalOnly.api("journal")).groups.find(g=>g.name===group).students.find(s=>s.name===student);
    assert.equal(Object.values(pasted.cells).find(c=>c.grade===5)?.comment,"Синтетическая запись");
    await receiver.close();

    const absent=path.join(temp,"retry.proverka");
    fs.rmSync(file);
    const r=await save(absent,true);
    assert.match(r.body.error,/Вымышленная работа\.txt/u);
    assert.equal(fs.existsSync(absent),false);
    await activeExportProgress.getByText("Не получилось",{exact:true}).waitFor();
    assert.deepEqual(errors,[]);
    console.log("OK: опция исключает исходники; полная копия восстановила работу и оценку; ошибка указала недоступный файл.");
  } finally {
    await browser?.close();
    await close();
    fs.rmSync(temp,{recursive:true,force:true});
  }
}
smoke().catch(e=>{console.error(e);process.exitCode=1;});
