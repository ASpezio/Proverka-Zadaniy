// Проверяет перенос предметов, РПД и привязок к заданию кнопками «Экспорт» и «Импорт».
"use strict";
const {chromium} = require("playwright");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

(async () => {
  const temp=fs.mkdtempSync(path.join(os.tmpdir(),"pv-curriculum-"));
  const {server,close}=require("./audit_smoke_server")();
  let browser;
  try {
    const source=await server(path.join(temp,"source")), target=await server(path.join(temp,"target"));
    const opts={onboarded:true,updates:{mode:"manual"},sound:false,animations:false};
    await source.api("set_settings",{settings:{...opts,teacher:"Источник",programs:["Направление из архива"]}});
    await target.api("set_settings",{settings:{...opts,teacher:"Не заменять",programs:["Своё направление"]}});
    await target.api("learning_save",{subject:"Свой предмет",items:[{code:"ОК 01",description:"Свой результат"}]});
    const task=path.join(temp,"ПР1. Анализ чисел.txt");
    fs.writeFileSync(task,"Вариант 1\nПроверьте арифметику на вымышленных данных.");
    await source.api("add_paths",{kind:"tasks",paths:[task],semester:"I"});
    const state=await source.api("state");
    assert.equal(state.sets.length,1);
    const set=state.sets[0].id, subject="Проверка данных", code="ИДОПК-1.1";
    await source.api("set_subject",{set,subject});
    await source.api("learning_save",{set,subject,items:[
      {code:"ОПК-1",description:"Проверять исходные данные"},
      {code,parent:"ОПК-1",description:"Выявлять неточные записи",know:"Правила сверки",can:"Сравнить таблицы",master:"Методика проверки"},
    ],selected:[code]});
    await source.api("rubric_set",{set,rubric:{enabled:true,items:[{name:"Сверка",max:10,competencies:[code]}],scale:{"5":85,"4":70,"3":50}}});
    browser=await chromium.launch();
    const errors=[];
    async function open(srv) {
      const page=await browser.newPage({viewport:{width:1280,height:850},reducedMotion:"reduce"});
      page.setDefaultTimeout(15000);
      page.on("pageerror",error=>errors.push(error.message));
      await page.goto(srv.base);
      await page.locator("#setBtn").click();
      return page;
    }
    const original=await open(source);
    await original.locator("#sExp").click();
    const exp=original.locator(".modal-veil.on").filter({has:original.getByRole("heading",{name:"Экспорт",exact:true})});
    assert.equal(await exp.locator('[data-part="curriculum"]').isChecked(),true);
    for(const part of ["settings","journal","results","looks"])
      await exp.locator(`[data-part="${part}"]`).uncheck();
    const file=path.join(temp,"Учебные данные.proverka");
    original.once("dialog", dialog=>dialog.accept(file));
    const exported=original.waitForResponse(r=>r.url()===source.base+"/api/export_all");
    await exp.getByRole("button",{name:"Сохранить файл…"}).click();
    const er=await exported;
    assert.equal(er.request().postDataJSON().parts.settings,false);
    assert.ok(er.ok(),JSON.stringify(await er.json()));
    assert.ok(fs.statSync(file).size>0);
    const manifest=await target.api("import_inspect",{path:file});
    assert.equal(manifest.parts.settings,false);
    assert.equal(manifest.parts.curriculum,true);

    const receiver=await open(target);
    receiver.once("dialog", dialog=>dialog.accept(file));
    await receiver.locator("#sImp").click();
    await receiver.locator("#impGo").waitFor();
    assert.equal(await receiver.locator('[data-imp="curriculum"]').inputValue(),"merge");
    assert.equal(await receiver.locator('[data-imp="settings"]').count(),0);
    const imported=receiver.waitForResponse(r=>r.url()===target.base+"/api/import_all");
    await receiver.locator("#impGo").click();
    const ir=await imported, restored=await ir.json();
    assert.ok(ir.ok(),restored.error);
    assert.equal(restored.sets.length,1);
    assert.equal(restored.sets[0].id,set);
    const settings=restored.settings;
    assert.equal(settings.teacher,"Не заменять");
    assert.ok(settings.subjects.includes(subject));
    assert.ok(settings.programs.includes("Направление из архива"));
    assert.ok(settings.programs.includes("Своё направление"));
    assert.ok(settings.subjects.includes("Свой предмет"));
    assert.deepEqual(settings.learning_links[set],{subject,codes:[code]});
    assert.equal(settings.set_subjects[set],subject);
    assert.ok(settings.learning_catalogs[subject].some(r=>r.code===code && r.parent==="ОПК-1" && r.know==="Правила сверки"));
    assert.deepEqual(settings.rubrics[set].items[0].competencies,[code]);
    assert.deepEqual(errors,[]);
    const undone=await target.api("undo");
    assert.ok(!undone.settings.subjects.includes(subject));
    assert.ok(undone.settings.subjects.includes("Свой предмет"));
    assert.ok(!undone.settings.programs.includes("Направление из архива"));
    await target.api("learning_save",{subject,items:[{code:"ОПК-1",description:"Локальное описание"}]});
    const onlyFile=path.join(temp,"Только предметы.proverka");
    const only={curriculum:true,settings:false,session:false,journal:false,results:false,looks:false,files:false};
    await source.api("export_all",{path:onlyFile,parts:only});
    const merged=await target.api("import_all",{path:onlyFile,parts:{...only,modes:{curriculum:"merge"}}});
    const getDesc=(data,id)=>data.settings.learning_catalogs[subject].find(r=>r.code===id)?.description;
    assert.equal(merged.sets.length,0);
    assert.equal(getDesc(merged,"ОПК-1"),"Локальное описание");
    assert.equal(getDesc(merged,code),"Выявлять неточные записи");
    const replaced=await target.api("import_all",{path:onlyFile,parts:{...only,modes:{curriculum:"replace"}}});
    assert.equal(getDesc(replaced,"ОПК-1"),"Проверять исходные данные");
    assert.equal(replaced.settings.teacher,"Не заменять");
    assert.ok(replaced.settings.subjects.includes("Свой предмет"));
    console.log("OK: предмет, РПД, привязка и рубрика восстановлены без замены общих настроек; отмена сохраняет прежний профиль.");
  } finally {
    await browser?.close();
    await close();
    fs.rmSync(temp,{recursive:true,force:true});
  }
})().catch(error=>{console.error(error);process.exitCode=1;});
