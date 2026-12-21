// Реальные кнопки и изолированные профили; не использовать учебные данные.
"use strict";
const assert=require("node:assert/strict"),fs=require("node:fs"),os=require("node:os"),path=require("node:path");
const {chromium}=require("playwright");
(async()=>{
  const temp=fs.mkdtempSync(path.join(os.tmpdir(),"pv-group-rule-")), servers=require("./audit_smoke_server")();
  let browser;
  try {
    let source=await servers.server(path.join(temp,"source"));
    const api=(method,payload)=>source.api(method,payload);
    const group="А-1",other="Б-2",student="Иванова Анна",otherStudent="Петров Олег", sem="1 семестр 2026/27",year="2026/2027",subject="Химия";
    const op=async(service,target,params)=>{const plan=await service.api("operation_preview",{target,params});
      return service.api("operation_apply",{target,params,revision:plan.revision});};
    for(const g of [group,other])await op(source,"journal_roster",{group:g,names:[student,otherStudent]});
    await api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},sound:false,animations:false}});
    for(const g of [group,other]) {
      await api("journal_topic",{group:g,code:"ПР1",topic:{kind:"work",subject:"",semester:sem}});
      await api("journal_set",{group:g,student,code:"ПР1",grade:4});
    }
    const groupView=async(g,filters={})=>(await api("journal",filters)).groups.find(x=>x.name===g);
    const term=async(g,who=student)=>(await groupView(g)).students.find(x=>x.name===who).attestations.find(x=>!x.subject)?.semesters[0];
    browser=await chromium.launch();
    const page=await browser.newPage({viewport:{width:1280,height:840},reducedMotion:"reduce"});page.setDefaultTimeout(7500);
    const errors=[];page.on("pageerror",e=>errors.push(e.message));
    await page.goto(source.base);await page.locator('[data-view="journal"]').click();await page.click("#jAttestation");
    const modal=page.locator(".at-modal");
    assert.equal(await modal.locator("#atSubject").inputValue(),"");
    assert.equal(await modal.locator("#atSubject option:checked").innerText(),`Без предмета · ${group}`);
    const save=async()=>{await modal.locator("#atSave").click();await page.locator('.ask-veil.on [data-a="1"]').click();await modal.locator(".at-scroll").waitFor();};
    await modal.locator("#atYear").fill(year);await modal.locator("#atSem0").selectOption(sem);
    await modal.locator("#atRequirement").selectOption("optional");await save();
    await modal.locator(`[data-at-credit="${student}"]`).click();
    await modal.getByText("Снять ручной зачёт",{exact:true}).waitFor();assert.equal((await term(group)).result,"+");
    await modal.locator(`[data-at-minus="${otherStudent}"]`).click();await modal.getByText("Снять ручной незачёт",{exact:true}).waitFor();
    assert.equal((await term(group,otherStudent)).result,"-");
    assert.equal(await term(other),undefined);
    assert.deepEqual((await api("journal")).subjects,[]);assert.deepEqual((await groupView(group)).assigned_subjects,[]);
    const file=path.join(temp,"Зачёты.xlsx");await api("journal_export",{format:"xlsx",path:file,group,sem_mode:"template",semesters:[sem],parts:["grades"],summary:false,competencies:false});
    const dest=await servers.server(path.join(temp,"dst"));
    await op(dest,"journal_roster",{group,names:[student,otherStudent]});
    const cmd={path:file,group,grades:true,attendance:false,import_credits:true,import_semester:sem,credit_year:year,overwrite:true};
    const plan=await dest.api("journal_import_xlsx",{...cmd,dry:true});
    assert.equal(plan.groups[0].credits,1,JSON.stringify(plan));assert.equal(plan.groups[0].noncredits,1);
    await op(dest,"journal_import_xlsx",{...cmd,dry:false});
    await dest.api("journal_group_rule",{group,rule:(await groupView(group)).unassigned_rule});
    const destGroup=(await dest.api("journal")).groups.find(x=>x.name===group);
    assert.deepEqual(destGroup.students.map(s=>s.attestation.semesters[0].result),["+","-"]);
    await api("journal_topic",{group,code:"Работа по химии",topic:{kind:"work",subject,semester:sem}});
    await api("journal_set",{group,student,code:"Работа по химии",grade:2});
    const filtered=await groupView(group,{f_subject:subject});
    assert.deepEqual(filtered.students[0].attestations,[]);assert.equal((await term(group)).average,4);
    for(const [kind,value] of [["graded_credit","4"],["exam","5"]]){
      await modal.locator("#atRules").click();await modal.locator("#atKind").selectOption(kind);await save();
      const choice=modal.locator(`[data-at-grade="${student}"]`);
      await Promise.all([page.waitForResponse(r=>r.url().endsWith("/api/journal_group_grade") && r.ok()), choice.selectOption(value)]);
      assert.equal((await term(group)).result,+value);
    }
    await modal.locator("#atClose").click();await modal.waitFor({state:"detached"});
    await source.stop();source=await servers.server(path.join(temp,"source"));
    assert.equal((await term(group)).result,5);assert.equal(await term(other),undefined);
    assert.equal((await groupView(group)).students[0].cells["Работа по химии"].grade,2);
    const stale={group,rule:null,previous:null};await assert.rejects(api("journal_group_rule",stale),/изменил/);
    const otherRule={kind:"graded_credit",academic_year:year,semesters:[{semester:sem}]};
    await api("journal_group_rule",{group:other,rule:otherRule});assert.equal((await groupView(other)).unassigned_rule.kind,"graded_credit");
    const mixed=path.join(temp,"Две группы.xlsx"),creditRule={...otherRule,kind:"credit"};
    await api("journal_group_rule",{group:other,rule:creditRule,previous:otherRule});
    await api("journal_group_rule",{group,rule:creditRule,previous:(await groupView(group)).unassigned_rule});
    await api("journal_semester_credit",{group:other,student,subject:"",semester:sem,academic_year:year,mark:"-"});
    await api("journal_export",{format:"xlsx",path:mixed,sem_mode:"template",semesters:[sem],parts:["grades"],summary:false,competencies:false});
    const fresh=await servers.server(path.join(temp,"mixed"));
    for(const g of [group,other]) {
      await op(fresh,"journal_roster",{group:g,names:[student,otherStudent]});await fresh.api("journal_group_rule",{group:g,rule:creditRule});
    }
    await op(fresh,"journal_import_xlsx",{...cmd,path:mixed,dry:false});
    const mixedView=await fresh.api("journal");
    const observed=g=>mixedView.groups.find(x=>x.name===g).students.find(s=>s.name===student).attestation.semesters[0].result;
    assert.equal(observed(group),"+");assert.equal(observed(other),"-");
    assert.deepEqual(errors,[]);
    console.log("PASS group-local attestation: UI +/− and grades, isolation, named filter, workbook round trip, reload and stale writes");
  } finally {await browser?.close();await servers.close();fs.rmSync(temp,{recursive:true,force:true});}
})().catch(e=>{console.error(e);process.exitCode=1;});
