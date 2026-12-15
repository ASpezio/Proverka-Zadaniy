// Только синтетические данные. Назначение группы не должно зависеть от фильтра или править оценки.
"use strict";
const {chromium} = require("playwright");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

(async () => {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), "pv-group-subjects-"));
  const {server, close} = require("./audit_smoke_server")();
  let browser;
  try {
    const data = path.join(temp,"first");
    let source = await server(data);
    const api = (method,p) => source.api(method,p);
    const first="Т-01", second="Т-02", old="Ранее изученный", a="Информатика", b='Язык «А» & "Б"', c="История";
    const student="Тестовый Студент", code="ПР 1";
    const group = async (name, client=source) => (await client.api("journal")).groups.find(g=>g.name===name);
    await api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},sound:false,animations:false,subjects:[a,b,c]}});
    for (const name of [first,second]) await api("group_save",{name,roster:[student]});
    await api("journal_topic",{group:second,code,topic:{kind:"work",subject:old,semester:"Первый",issued:"2024-10-04"}});
    await api("journal_set",{group:second,student,code,grade:5});
    const original = await group(second);
    browser = await chromium.launch({executablePath:process.env.CHROMIUM || process.env.PV_CHROMIUM || undefined});
    const page = await browser.newPage({viewport:{width:1140,height:800},reducedMotion:"reduce"});
    page.setDefaultTimeout(7500);
    const errors = [];
    page.on("pageerror",err=>errors.push(err.message));
    const enter = async () => {
      await page.goto(source.base);
      await page.locator('[data-view="journal"]').click();
      await page.locator("#jGroupSubjects").waitFor();
    };
    const dialog = page.locator(".modal-veil.on").filter({has:page.locator("#jSubjectsSave")});
    const box = subject => dialog.getByRole("checkbox",{name:subject,exact:true});
    const save = async () => {
      const result = page.waitForResponse(r=>r.url()===source.base+"/api/journal_group_subjects");
      await dialog.locator("#jSubjectsSave").click();
      const response = await result;
      assert.ok(response.ok(), await response.text());
      await dialog.waitFor({state:"detached"});
    };
    await enter();
    await page.locator("#jGroupSubjects").click();
    await box(a).check();
    await box(b).check();
    await save();
    assert.deepEqual((await group(first)).assigned_subjects,[a,b]);
    assert.deepEqual((await group(first)).topics,[]);
    assert.deepEqual(await group(second),original);
    assert.deepEqual(await page.locator("#jfSub optgroup").first().locator("option").allTextContents(),[a,b]);
    const filtered = page.waitForResponse(r=>r.url()===source.base+"/api/journal");
    await page.locator("#jfSub").selectOption(a);
    await filtered;
    await page.locator('.group-tabs [data-g="'+second+'"]').click();
    await page.locator('#jMode [data-m="att"]').click();
    await page.locator("#jGroupSubjects").click();
    assert.ok(!(await box(a).isChecked()));
    assert.ok((await dialog.innerText()).includes("есть темы"));
    await box(c).check();
    await save();
    assert.equal(await page.locator("#jfSub").inputValue(),a);
    assert.deepEqual((await group(second)).assigned_subjects,[c]);
    assert.deepEqual((await group(second)).students,original.students);
    assert.deepEqual((await group(first)).assigned_subjects,[a,b]);
    for (const payload of [{group:"Несуществующая",subjects:[a]},{group:first,subjects:[c,"Неизвестный"]},
      {group:first,subjects:[a,1]},{group:first},{group:first,subjects:[a],previous_subjects:[]}]) {
      await assert.rejects(api("journal_group_subjects",payload));
    }
    await source.stop();
    source = await server(data);
    await enter();
    await page.locator('.group-tabs [data-g="'+first+'"]').click();
    await page.locator("#jGroupSubjects").click();
    assert.ok(await box(a).isChecked());
    assert.ok(await box(b).isChecked());
    await box(a).uncheck();
    await save();
    assert.deepEqual((await group(first)).assigned_subjects,[b]);
    assert.deepEqual((await group(second)).assigned_subjects,[c]);
    assert.deepEqual((await group(second)).students,original.students);
    const parts = {journal:true,settings:false,curriculum:false,session:false,results:false,looks:false,files:false};
    const file = path.join(temp,"одна группа.proverka");
    await api("export_all",{path:file,parts:{...parts,groups:[first]}});
    const target = await server(path.join(temp,"second"));
    await target.api("set_settings",{settings:{subjects:[a]}});
    await target.api("group_save",{name:second,roster:[student]});
    await target.api("journal_group_subjects",{group:second,subjects:[a]});
    await target.api("import_all",{path:file,parts:{...parts,merge:true}});
    assert.deepEqual((await group(first,target)).assigned_subjects,[b]);
    assert.deepEqual((await group(second,target)).assigned_subjects,[a]);
    assert.deepEqual((await group(second,target)).topics,[]);
    const renamed="Т-03";
    await api("group_save",{old_name:second,name:renamed});
    assert.deepEqual((await group(renamed)).assigned_subjects,[c]);
    await api("journal_group_subjects",{group:renamed,subjects:[]});
    assert.deepEqual((await group(renamed)).topic_subjects,[old]);
    assert.equal((await group(renamed)).students[0].cells[code].grade,5);
    assert.deepEqual(errors,[]);
    console.log("OK: group subjects / grades + attendance / reload / validation / selective transfer / rename");
  } finally {
    await browser?.close();
    await close();
    fs.rmSync(temp,{recursive:true,force:true});
  }
})().catch(err=>{console.error(err);process.exitCode=1;});
