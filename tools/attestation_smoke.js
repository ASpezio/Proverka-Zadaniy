// Через реальную форму и API на одноразовых данных, без трогания журнала преподавателя.
"use strict";
const {chromium} = require("playwright");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

(async () => {
  const temp=fs.mkdtempSync(path.join(os.tmpdir(),"pv-attestation-"));
  const {server,close}=require("./audit_smoke_server")();
  let browser;
  try {
    let source=await server(temp);
    const api=(method,payload)=>source.api(method,payload);
    const group="ТЕСТ-20", subject="Анализ данных", s1="1 семестр 2024/25", s2="2 семестр 2024/25";
    const [alice,bob,cat,dan,empty]=["Пример А","Пример Б","Пример В","Пример Г","Пример Д"];
    const settings={onboarded:true,updates:{mode:"manual"},sound:false,animations:false,subjects:[subject]};
    await api("set_settings",{settings});
    const params={group,names:[alice,bob,cat,dan,empty]};
    const plan=await api("operation_preview",{target:"journal_roster",params});
    await api("operation_apply",{target:"journal_roster",params,revision:plan.revision});
    const topic=(code,semester,kind="work")=>api("journal_topic",{group,code,topic:{kind,subject,semester}});
    const grade=(student,code,grade,extra={})=>api("journal_set",{group,student,code,grade,...extra});
    const inspect=async(student,opts={})=>(await api("journal",opts)).groups.find(g=>g.name===group).students.find(s=>s.name===student).attestation;
    for(const code of ["П1","П2","П3","П4","П5"]) {
      await topic(code,s1);
      await grade(alice,code,4.3);
      if(code!=="П1") await grade(cat,code,4);
      if(code==="П1") await grade(dan,code,4);
    }
    await topic("И1",s1,"exam");
    await topic("И2",s2,"test");
    await topic("П6",s2);
    for(const person of [alice,bob,dan])await grade(person,"И1",2.5);
    await grade(cat,"И1",4,{comment:"обнаружено списывание"});
    await grade(alice,"П6",5);
    await grade(alice,"И2",2.49);
    for(const [date,discipline,mark] of [["2024-10-04",subject,"+"],["2024-10-05","Другой","н"],["2025-03-01",subject,"н"]]){
      await api("journal_lesson",{group,date,subject:discipline});
      await api("journal_marks",{group,marks:[{student:alice,date,mark}]});
    }
    // Дата в будущем принадлежит первому семестру по календарю этой тестовой группы.
    await api("journal_semester_periods",{periods:[{name:s1,start:"2999-09-01",end:"2999-12-31",groups:[group]}]});
    await api("journal_lesson",{group,date:"2999-11-01",subject});
    await api("journal_marks",{group,marks:[{student:alice,date:"2999-11-01",mark:"н"}]});
    await api("journal_lesson",{group,date:"2024-10-08",subject});
    const before=(await api("journal")).entries;
    browser=await chromium.launch();
    const page=await browser.newPage({viewport:{width:1280,height:840},reducedMotion:"reduce"});
    page.setDefaultTimeout(9000);
    const errors=[];
    page.on("pageerror",error=>errors.push(error.message));
    await page.goto(source.base);
    await page.locator('[data-view="journal"]').click();
    await page.locator("#jfSem").waitFor();
    await page.locator("#jAttestation").click();
    const dialog=page.locator(".at-modal");
    const active=dialog.and(page.locator(".on:not([inert])"));
    const pane=active.locator("#atPane");
    const closeAttestation=async()=>{
      await active.locator("#atClose").click();
      // Простое окно исчезает сразу, но удаляется из DOM после перехода.
      await dialog.waitFor({state:"detached"});
    };
    await active.locator("#atSubject").selectOption(subject);
    await active.locator("#atCount").selectOption("2");
    await active.locator("#atYear").fill("2024/2025");
    await active.locator("#atSem0").selectOption(s1);
    await active.locator("#atSem1").selectOption(s2);
    await active.locator("#atTest0").selectOption("И1");
    await active.locator("#atTest1").selectOption("И2");
    await active.locator("#atAuto1").uncheck();
    const fits=()=>active.locator(".modal-body").evaluate(el=>el.scrollWidth<=el.clientWidth+1);
    assert.ok(await fits());
    await page.setViewportSize({width:680,height:620});
    assert.ok(await fits());
    await page.setViewportSize({width:1280,height:840});
    await active.locator("#atSave").click();
    await page.locator('.ask-veil.on [data-a="1"]').click();
    await pane.locator(".at-scroll").waitFor();
    assert.ok((await pane.innerText()).includes("автомат"));
    assert.deepEqual(await pane.getByRole("rowheader").allTextContents(),[alice,bob,cat,dan,empty]);
    assert.deepEqual(errors,[]);
    await closeAttestation();
    const cells=page.locator('button[data-at-name="Пример А"]');
    assert.equal(await cells.count(),3);
    await cells.nth(1).click();
    await active.locator("#atShowAll").waitFor();
    const rows=pane.locator("tbody tr");
    await rows.getByRole("rowheader",{name:alice,exact:true}).waitFor();
    assert.equal(await rows.count(),1);
    await closeAttestation();
    assert.equal((await api("journal")).entries,before);
    const a=await inspect(alice,{f_semester:s2,f_subject:subject,missing_two:true});
    assert.equal(a.semesters[0].automatic,true);
    assert.equal(a.semesters[0].average,4.3);
    assert.equal(a.semesters[0].attendance,100);
    assert.equal(a.semesters[0].held,1);
    // Вся группа не отмечена: в знаменателе нет занятия. Если преподаватель начал
    // заполнять журнал и пропустил конкретного студента, автомат временно недоступен.
    await api("journal_marks",{group,marks:[{student:bob,date:"2024-10-08",mark:"+"}]});
    assert.equal((await inspect(alice)).semesters[0].attendance_unknown,1);
    assert.equal((await inspect(alice)).semesters[0].automatic,false);
    await api("journal_marks",{group,marks:[{student:bob,date:"2024-10-08",mark:""}]});
    assert.equal(a.semesters[1].result,null);
    assert.equal(a.result,null);
    await grade(alice,"И2",2.5);
    assert.equal((await inspect(alice)).result,"+");
    assert.equal((await inspect(dan)).semesters[0].result,"+");
    assert.equal((await inspect(bob)).semesters[0].debts,5);
    assert.equal((await inspect(bob)).semesters[0].locked,true);
    await grade(bob,"П1",3);
    assert.equal((await inspect(bob)).semesters[0].result,null);
    assert.equal((await inspect(cat)).semesters[0].cheated,false);
    await grade(cat,"И1",4,{violation:"plagiarism"});
    assert.equal((await inspect(cat)).semesters[0].retake,true);
    await grade(cat,"И1",4,{violation:"none"});
    await source.stop();
    source=await server(temp);
    assert.equal((await inspect(cat)).semesters[0].status,"debtor");
    assert.equal((await inspect(bob)).semesters[0].status,"debtor");
    await grade(cat,"П1",2);
    assert.equal((await inspect(cat)).semesters[0].result,null);
    await grade(cat,"П1",3);
    assert.equal((await inspect(cat)).semesters[0].result,"+");
    for(const code of ["П2","П3","П4","П5"])await grade(bob,code,3);
    assert.equal((await inspect(bob)).semesters[0].result,"+");
    const rule=(await api("journal")).attestation_rules[subject];
    const change=opts=>api("set_settings",{settings:{attestation_rules:{[subject]:{...rule,...opts}}}});
    await change({kind:"graded_credit",cumulative:true,test_requirement:"optional"});
    const scored=await inspect(alice);
    assert.equal(scored.semesters[1].debts,0);
    assert.equal(scored.semesters[1].attendance,50);
    assert.equal(scored.semesters[1].average,4.42);
    assert.equal(scored.semesters[0].result,3.4);
    assert.equal((await inspect(empty)).result,null);
    await grade(alice,"И1",null);
    await change({test_requirement:"except_auto"});
    assert.equal((await inspect(alice)).semesters[0].automatic,true);
    await change({kind:"exam",test_requirement:"always",semesters:rule.semesters.slice(0,1)});
    assert.equal((await inspect(alice)).result,null);
    await grade(alice,"И1",2.5);
    assert.equal((await inspect(alice)).result,3.4);
    await topic("Т1",s1,"test");
    await grade(alice,"Т1",4);
    assert.equal((await inspect(alice)).result,3.6); // (4,3 + 4 + 2,5) / 3.
    await change({kind:"exam",score_mode:"final",semesters:rule.semesters.slice(0,1)});
    assert.equal((await inspect(alice)).result,2.5);
    await change({kind:"graded_credit",round_grade:true,semesters:rule.semesters.slice(0,1)});
    assert.equal((await inspect(alice)).result,4);
    await assert.rejects(change({test_min:6}));
    await assert.rejects(change({semesters:[rule.semesters[0],rule.semesters[0]]}));
    assert.deepEqual(errors,[]);
    console.log("OK: аттестация в журнале, 1/2 семестра, автомат, итоговые тесты, долги и пересдача после перезапуска.");
  } finally {
    await browser?.close();
    await close();
    fs.rmSync(temp,{recursive:true,force:true});
  }
})().catch(error=>{console.error(error);process.exitCode=1;});
