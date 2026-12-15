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
    const groupView=async(opts={})=>(await api("journal",opts)).groups.find(g=>g.name===group);
    const studentView=async(student,opts={})=>(await groupView(opts)).students.find(s=>s.name===student);
    const inspect=async(student,opts={})=>(await studentView(student,opts)).attestation;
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
    const headerOrder = () => page.locator(".jt thead th").evaluateAll(items =>
      items.filter(el=>el.matches(".th-topic,.at-head"))
        .map(el=>el.dataset.topic || el.lastChild.textContent));
    const firstPeriod = ["П1","П2","П3","П4","П5","И1","1 сем."];
    assert.deepEqual(await headerOrder(),[...firstPeriod,"П6","И2","2 сем.","Предмет"]);
    const bands = page.locator(".jt thead [data-period]");
    assert.deepEqual(await bands.allTextContents(),["1 семестр 2024/2025","2 семестр 2024/2025"]);
    assert.deepEqual(await bands.evaluateAll(items=>items.map(el=>el.colSpan)), [7,3]);
    const toggleYear = async on => {
      await page.click("#jCols");
      await page.locator("#jHideYear").setChecked(on);
      await page.locator(".jt th[data-period]").first().getByText(on ? "1 семестр" : "1 семестр 2024/2025", {exact:true}).waitFor();
      await page.locator(".modal-veil.on [data-close2]").click();
      await page.locator("#jHideYear").waitFor({state:"detached"});
    };
    await toggleYear(true);
    assert.deepEqual(await bands.allTextContents(),["1 семестр","2 семестр"]);
    const byPeriod = await api("journal_preview",{format:"xlsx",group,f_subject:subject,f_semester:s1,parts:["grades"]});
    assert.equal(byPeriod.pages[0].blocks[0].period,"1 семестр");
    await toggleYear(false);
    const columnMode = async (before,after) => {
      await page.locator("#jAttestation").click();
      await active.locator("#atSubject").selectOption(subject);
      assert.equal(await active.locator("#atColumn1").inputValue(),before);
      await active.locator("#atColumn1").selectOption(after);
      await active.locator("#atSave").click();
      await page.locator('.ask-veil.on [data-a="1"]').click();
      await pane.locator(".at-scroll").waitFor();
      await closeAttestation();
    };
    await columnMode("auto","hide");
    assert.deepEqual(await headerOrder(),[...firstPeriod,"П6","И2","Предмет"]);
    assert.deepEqual(await bands.evaluateAll(items=>items.map(el=>el.colSpan)),[7,2]);
    assert.equal(await cells.count(),2);
    assert.equal((await inspect(alice)).semesters[1].test_debt,true);
    await columnMode("hide","auto");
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
    // У всей группы пусто, затем есть только чужая отметка: пропущенная дата
    // не должна превращать 4/5 в 100 % при автомате ни в одном варианте.
    const extraDays=["2024-10-06","2024-10-07","2024-10-08","2024-10-09"];
    for(const date of extraDays) await api("journal_lesson",{group,date,subject});
    await api("journal_marks",{group,marks:extraDays.slice(0,3).map(date=>({student:alice,date,mark:"+"}))});
    for(const bobMark of ["","+"]) {
      if(bobMark) await api("journal_marks",{group,marks:[{student:bob,date:extraDays[3],mark:bobMark}]});
      const row=await studentView(alice,{f_semester:s1,f_subject:subject});
      const term=row.attestation.semesters[0];
      assert.equal(row.att_pct,80);
      assert.equal(term.attendance,row.att_pct);
      assert.equal(term.held,5);
      assert.equal(term.attendance_unknown,1);
      assert.equal(term.automatic,false);
      assert.match(term.auto_reason,/неотмеченные занятия: 1/);
    }
    await api("journal_marks",{group,marks:[{student:alice,date:extraDays[3],mark:"+"}]});
    assert.equal((await inspect(alice)).semesters[0].automatic,true);
    for(const date of extraDays) await api("journal_lesson",{group,date,remove:true});
    assert.equal((await inspect(alice)).semesters[0].held,1);
    assert.equal(a.semesters[1].result,null);
    assert.equal(a.semesters[1].test_debt,true);
    assert.equal(a.semesters[1].debts,0);
    assert.equal(a.result,null);
    await grade(alice,"И2",2.5);
    assert.equal((await inspect(alice)).semesters[1].test_debt,false);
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
    const firstTerm={f_semester:s1,f_subject:subject,missing_two:true};
    // Единственная итоговая аттестация определяется и без вручную выбранного кода.
    await change({test_requirement:"except_auto",semesters:[{...rule.semesters[0],test_code:""},rule.semesters[1]]});
    const firstAuto=(await inspect(alice)).semesters[0];
    assert.equal(firstAuto.automatic,true);
    assert.equal(firstAuto.test_exempt,true);
    assert.equal(firstAuto.average,4.3);
    assert.equal(firstAuto.test_code,"И1");
    assert.equal(firstAuto.result,"+");
    const exemptView=await groupView(firstTerm);
    const exam=exemptView.topics.find(t=>t.code==="И1");
    assert.equal(exam.attestation_final,true);
    assert.equal(exam.due,false);
    const exemptRow=exemptView.students.find(s=>s.name===alice);
    assert.equal(exemptRow.missing,0);
    assert.equal(exemptRow.cells["И1"],undefined);
    assert.equal((await api("journal_fill",{group,codes:["И1"],grade:2})).filled,0);
    assert.equal((await studentView(alice,firstTerm)).cells["И1"],undefined);
    assert.ok(exemptView.students.find(s=>s.name===empty).missing>0); // настоящие несданные работы
    assert.equal((await groupView({f_subject:subject})).topics.find(t=>t.code==="И2").attestation_final,true);
    const excel=await api("journal_preview",{...firstTerm,format:"xlsx",group,parts:["grades"]});
    const blocks=excel.pages.flatMap(p=>p.blocks);
    const matching=blocks.filter(b=>b.rows.some(row=>row.includes(alice)) && b.heads.some(h=>h.startsWith("И1")));
    assert.ok(matching.length);
    for(const block of matching) {
      const col=block.heads.findIndex(h=>h.startsWith("И1"));
      assert.equal(block.rows.find(row=>row.includes(alice))[col],"");
    }
    await change({kind:"exam",test_requirement:"always",semesters:rule.semesters.slice(0,1)});
    assert.equal((await inspect(alice)).result,null);
    assert.equal((await inspect(alice)).semesters[0].status,"test");
    assert.equal((await studentView(alice,firstTerm)).missing,0); // требование только в аттестации
    await grade(alice,"И1",2.5);
    assert.equal((await inspect(alice)).result,3.4);
    await topic("Т1",s1,"test");
    await grade(alice,"Т1",4);
    assert.equal((await inspect(alice)).result,3.6); // (4,3 + 4 + 2,5) / 3.
    await change({kind:"exam",score_mode:"final",semesters:rule.semesters.slice(0,1)});
    assert.equal((await inspect(alice)).result,2.5);
    await change({kind:"graded_credit",round_grade:true,semesters:rule.semesters.slice(0,1)});
    assert.equal((await inspect(alice)).result,4);
    // Отдельное правило без пересдачи: форма → ручная пометка → перезапуск → исправление.
    await change({test_requirement:"optional"});
    await grade(alice,"Т1",5);
    await grade(alice,"И1",5);
    assert.equal((await inspect(alice)).semesters[0].automatic,true);
    const openJournal = async () => {
      await page.goto(source.base);
      await page.locator('[data-view="journal"]').click();
      await page.locator("#jfSem").waitFor();
    };
    await openJournal();
    await page.locator("#jAttestation").click();
    await active.locator("#atSubject").selectOption(subject);
    const cheating = active.locator("#atCheating");
    assert.equal(await cheating.inputValue(),"all");
    await cheating.selectOption({label:"Не засчитывать тест, без пересдачи"});
    assert.equal(await cheating.inputValue(),"no_retake");
    assert.match(await active.locator("#atCheatingHelp").innerText(),/Пересдача не назначается/);
    await page.setViewportSize({width:680,height:620});
    assert.ok(await fits());
    await page.setViewportSize({width:1280,height:840});
    await active.locator("#atSave").click();
    await page.locator('.ask-veil.on [data-a="1"]').click();
    await pane.locator(".at-scroll").waitFor();
    assert.doesNotMatch(await pane.innerText(),/Пересдача принята/);
    await closeAttestation();
    const setViolation = async value => {
      await page.locator('.jt td.cell[data-s="Пример А"][data-c="И1"]').click();
      await page.locator('#jcViol [data-v="'+value+'"]').click();
      await page.locator("#jcSave").click();
      await page.locator("#drawer.on").waitFor({state:"detached"});
    };
    await setViolation("plagiarism");
    assert.equal(await cells.first().innerText(),"Не зачтён");
    await cells.first().click();
    await pane.locator(".at-scroll").waitFor();
    assert.match(await pane.innerText(),/Тест не засчитан, пересдача не предусмотрена/);
    assert.doesNotMatch(await pane.innerText(),/Пересдача принята|Нужна пересдача/);
    await closeAttestation();
    await page.goto("about:blank");
    await source.stop();
    source=await server(temp);
    assert.equal((await api("journal")).attestation_rules[subject].cheating,"no_retake");
    const rejected=await inspect(alice);
    assert.equal(rejected.result,null);
    assert.equal(rejected.semesters[1].result,"+");
    const first=rejected.semesters[0];
    assert.equal(first.status,"test_rejected");
    assert.equal(first.test_grade,5);
    assert.equal(first.result,null);
    for(const key of ["automatic","eligible","retake","strict","locked"])assert.equal(first[key],false,key);
    assert.equal((await inspect(cat)).semesters[0].cheated,false);
    assert.equal((await inspect(bob)).semesters[0].locked,true);
    for (const format of ["xlsx","docx"]) {
      const preview=await api("journal_preview",{format,group,f_subject:subject,f_semester:s1,parts:["grades"]});
      const blocks=format==="xlsx" ? preview.pages[0].blocks : preview.pages;
      const isCredit=h=>h.startsWith("Зачёт за семестр");
      const block=blocks.find(b=>b.heads.some(isCredit) && b.rows.some(r=>r.includes(alice)));
      assert.ok(block,format+": "+JSON.stringify(blocks.map(b=>b.heads)));
      assert.equal(block.rows.find(row=>row.includes(alice))[block.heads.findIndex(isCredit)],"");
    }
    await openJournal();
    await page.locator("#jAttestation").click();
    await active.locator("#atSubject").selectOption(subject);
    assert.equal(await cheating.inputValue(),"no_retake");
    await closeAttestation();
    await setViolation("none");
    assert.equal((await inspect(alice)).semesters[0].automatic,true);
    assert.equal((await inspect(alice)).result,"+");
    await change({cheating:"all"});
    assert.equal((await inspect(alice)).semesters[0].cheated,false);
    await grade(cat,"П1",0);
    await openJournal();
    const returnedCell=page.locator(`td.cell[data-s="${cat}"][data-c="П1"]`);
    await returnedCell.waitFor();
    assert.equal(await returnedCell.textContent(),"");
    assert.match(await returnedCell.getAttribute("title"),/Возвращена на доработку/);
    await grade(cat,"П1",4);
    // Балл ниже проходного не превращается в сданный тест из-за оценки «2».
    await change({test_min:2});
    await grade(alice,"И2",1.9);
    const low=(await inspect(alice)).semesters[1];
    assert.equal(low.test_raw,1.9);
    assert.equal(low.test_grade,2);
    assert.equal(low.test_debt,true);
    assert.equal(low.debts,0);
    await openJournal();
    assert.equal(await cells.nth(1).innerText(),"Долг за тест");
    await cells.nth(1).click();
    await pane.locator(".at-scroll").waitFor();
    assert.match(await pane.innerText(),/исходный балл 1,9, оценка 2/);
    assert.match(await pane.innerText(),/Долг за итоговый тест/);
    await closeAttestation();
    await grade(alice,"И2",2.5);
    // В группе с заполненным списком предмет без тем не должен скрывать студентов.
    const other="Без тем";
    await api("set_settings",{settings:{attestation_rules:{[subject]:rule,[other]:rule}}});
    await openJournal();
    await page.locator("#jAttestation").click();
    await active.locator("#atSubject").selectOption(other);
    await active.locator("#atResults").click();
    await pane.getByText("Нет результатов по предмету",{exact:true}).first().waitFor();
    assert.deepEqual(await pane.getByRole("rowheader").allTextContents(),params.names);
    assert.doesNotMatch(await pane.innerText(),/В группе пока нет студентов/);
    await active.locator("#atSubject").selectOption(subject);
    await pane.locator(".at-scroll").waitFor();
    assert.match(await pane.innerText(),/автомат/);
    assert.deepEqual(await pane.getByRole("rowheader").allTextContents(),params.names);
    await closeAttestation();
    const rosterOnly={group:"ТЕСТ-21",names:["Студент 01","Студент 02"]};
    const rosterPlan=await api("operation_preview",{target:"journal_roster",params:rosterOnly});
    await api("operation_apply",{target:"journal_roster",params:rosterOnly,revision:rosterPlan.revision});
    await openJournal();
    await page.locator('.group-tabs [data-g="ТЕСТ-21"]').click();
    await page.locator("#jAttestation").click();
    await active.locator("#atSubject").selectOption(other);
    await active.locator("#atResults").click();
    await pane.locator(".at-scroll").waitFor();
    assert.deepEqual(await pane.getByRole("rowheader").allTextContents(),rosterOnly.names);
    assert.doesNotMatch(await pane.innerText(),/В группе пока нет студентов/);
    await closeAttestation();
    // Предмет отдельно задаёт, считать ли обычные нарушения долгами.
    // Сохраняются сами пометки и независимые причины долга; финальный тест не подчиняется этой настройке.
    const manual={violation:"plagiarism"};
    await grade(alice,"И1",null);
    await grade(alice,"П1",4.3,manual);
    await grade(alice,"Т1",4.3,manual);
    const opt={test_requirement:"except_auto",test_min:2.5,cheating:"no_retake",debt_limit:2};
    const journalOpts={viol_debt:"off",viol_debt_grade:"keep",text_rules:[{text:"не та работа",as:"debt"}]};
    await api("set_settings",{settings:{journal_opts:journalOpts}});
    await change(opt);
    assert.equal((await inspect(alice)).semesters[0].automatic,true);
    await change({...opt,ordinary_violation_debt:"count"});
    const count=(await inspect(alice)).semesters[0];
    assert.equal(count.debts,2);
    assert.equal(count.automatic,false);
    assert.equal(count.average,4.3);
    assert.equal(count.status,"debtor");
    assert.equal((await studentView(alice,firstTerm)).missing,2);
    await openJournal();
    await page.locator('.group-tabs [data-g="'+group+'"]').click();
    await page.locator("#jAttestation").click();
    await active.locator("#atSubject").selectOption(subject);
    const violationDebt=active.locator("#atViolationDebt");
    assert.equal(await violationDebt.inputValue(),"count");
    assert.match(await page.locator("#jBody .j-legend").textContent(),/нарушение по работе или обычному тесту считается долгом/);
    await violationDebt.selectOption({label:"Не считать долгом"});
    await active.locator("#atSave").click();
    await page.locator('.ask-veil.on [data-a="1"]').click();
    await pane.locator(".at-scroll").waitFor();
    assert.match(await pane.getByRole("row",{name:new RegExp(alice)}).innerText(),/автомат/);
    await closeAttestation();
    assert.equal((await api("journal")).attestation_rules[subject].ordinary_violation_debt,"ignore");
    await api("set_settings",{settings:{journal_opts:{...journalOpts,viol_debt:"all"}}});
    const ignore=(await inspect(alice)).semesters[0];
    assert.equal(ignore.debts,0);
    assert.equal(ignore.automatic,true);
    const withViolations=await studentView(alice,firstTerm);
    assert.equal(withViolations.missing,0);
    assert.equal(withViolations.viol_copy,2);
    assert.equal(withViolations.cells["П1"].violation,"plagiarism");
    assert.equal(withViolations.cells["Т1"].viol_debt,false);
    // В обычном зачёте 2 списанных, но оценённых работы также не блокируют плюс.
    const ordinary={...opt,ordinary_violation_debt:"ignore",test_requirement:"always",
      semesters:rule.semesters.map(t=>({...t,auto:false}))};
    await change(ordinary);
    await grade(alice,"И1",2.5);
    assert.equal((await inspect(alice)).semesters[0].status,"passed");
    for (const [value,extra] of [[2.3,manual],[0,manual],[4.3,{...manual,comment:"не та работа"}]]) {
      await grade(alice,"П2",value,extra);
      const real=(await inspect(alice)).semesters[0];
      assert.deepEqual(real.debt_codes,["П2"]);
    }
    await grade(alice,"П2",4.3,{violation:"none"});
    await grade(alice,"И1",5,manual);
    assert.equal((await inspect(alice)).semesters[0].status,"test_rejected");
    assert.equal((await studentView(alice,firstTerm)).missing,0);
    await grade(alice,"И1",null);
    await change({...opt,ordinary_violation_debt:"ignore"});
    // Настройка долг/средний остаётся независимой: «долг вместо оценки» не возвращает балл.
    await api("set_settings",{settings:{journal_opts:{...journalOpts,viol_debt:"all",viol_debt_grade:"drop"}}});
    const dropped=await studentView(alice,firstTerm);
    assert.equal(dropped.missing,0);
    assert.ok(!dropped.semester_result.included.includes("П1"));
    assert.ok(!dropped.semester_result.included.includes("Т1"));
    await openJournal();
    await page.locator('.group-tabs [data-g="'+group+'"]').click();
    assert.match(await page.locator("#jBody .j-legend").textContent(),/нарушение по работе или обычному тесту не считается долгом/);
    await page.locator('button[data-jr-final="'+alice+'"]').click();
    assert.match(await page.locator(".ji-calc").innerText(),/Оценка исключена из среднего по настройкам журнала/);
    await grade(alice,"П1",4.29,{violation:"none"});
    assert.equal((await inspect(alice)).semesters[0].average,4.3); // (4,29 + 4 × 4,3) / 5
    assert.equal((await inspect(alice)).semesters[0].automatic,true);
    await grade(alice,"П1",4.25);
    assert.match((await inspect(alice)).semesters[0].auto_reason,/средний балл от 4,3/);
    await assert.rejects(change({ordinary_violation_debt:"unknown"}));
    await assert.rejects(change({cheating:"unknown"}));
    await assert.rejects(change({test_min:6}));
    await assert.rejects(change({semesters:[rule.semesters[0],rule.semesters[0]]}));
    // Ручное решение после выставления оценок и получения файла: ранее
    // зачтённый семестр с 4 долгами из пороговых 5, другой предмет и семестр не затрагиваются.
    const manualGroup="Ручная фиксация", otherSubject="Другой предмет";
    const manualRule={...rule,require_all:true,test_requirement:"always",debt_limit:5,
      semesters:[{semester:s1,test_code:"З1",auto:false},{semester:s2,test_code:"З2",auto:false}]};
    const otherRule={...manualRule,semesters:[{semester:s1,test_code:"О1",auto:false}]};
    const names=[alice,bob,cat];
    await api("group_save",{name:manualGroup,roster:names});
    await api("set_settings",{settings:{subjects:[subject,otherSubject],
      attestation_rules:{[subject]:manualRule,[otherSubject]:otherRule}}});
    const add=(code,semester,discipline=subject,kind="work")=>api("journal_topic",
      {group:manualGroup,code,topic:{kind,subject:discipline,semester}});
    const save=(student,code,grade)=>api("journal_set",{group:manualGroup,student,code,grade});
    const debtWorks=["Р1","Р2","Р3","Р4"];
    for(const code of [...debtWorks,"Р5"]) await add(code,s1);
    await add("Р6",s2);
    await add("З1",s1,subject,"exam");
    await add("З2",s2,subject,"exam");
    await add("РО",s1,otherSubject);
    await add("О1",s1,otherSubject,"exam");
    for(const person of names) {
      for(const code of debtWorks) await save(person,code,person===cat?4.3:0);
      for(const code of ["Р5","Р6","РО"]) await save(person,code,4.3);
      await save(person,"З1",person===cat?2.4:3);
      await save(person,"З2",3);
      await save(person,"О1",3);
    }
    const manualView=async()=>(await api("journal")).groups.find(g=>g.name===manualGroup);
    const course=(g,person,discipline=subject)=>g.students.find(s=>s.name===person).attestations.find(c=>c.subject===discipline);
    const manualResult=async()=>(course(await manualView(),alice)).semesters[0];
    const exportSettings={format:"xlsx",group:manualGroup,f_subject:subject,f_semester:s1,parts:["grades"]};
    const exportMark=async() => {
      const preview=await api("journal_preview",exportSettings);
      const isCredit=h=>h.startsWith("Зачёт за семестр");
      const block=preview.pages.flatMap(p=>p.blocks)
        .find(b=>b.heads.some(isCredit) && b.rows.some(r=>r.includes(alice)));
      assert.ok(block);
      return {snapshot:preview.snapshot,text:block.rows.find(r=>r.includes(alice))[block.heads.findIndex(isCredit)]};
    };
    const originalExport=await exportMark();
    assert.equal(originalExport.text,"+");
    const oldFile=path.join(temp,"старый отчёт.xlsx");
    await api("journal_export",{...exportSettings,snapshot:originalExport.snapshot,path:oldFile});
    const bytes=fs.readFileSync(oldFile);
    const journalBefore=await manualView();
    assert.equal(course(journalBefore,alice).semesters[0].debts,4);
    assert.equal(course(journalBefore,alice).semesters[0].at_limit,false);
    assert.equal(course(journalBefore,alice).semesters[0].locked,false);
    const target={group:manualGroup,subject,semester:s1,student:alice,academic_year:manualRule.academic_year};
    await assert.rejects(api("journal_attestation_fix",{...target,student:cat}),/Нет долгов по работам/);
    await assert.rejects(api("journal_attestation_fix",{...target,academic_year:"1900/1901"}),/не найден/);
    const resultTab=async()=>{
      await openJournal();
      await page.getByRole("button",{name:manualGroup,exact:false}).first().click();
      await page.locator("#jAttestation").click();
      await active.locator("#atSubject").selectOption(subject);
      await active.locator("#atResults").click();
      await pane.locator(".at-scroll").waitFor();
    };
    const fixPane=(person=alice)=>pane.locator("tbody tr").filter({has:page.getByRole("rowheader",{name:person,exact:true})});
    const action=async(name)=>{
      await fixPane().getByRole("button",{name,exact:true}).click();
      await page.locator('.ask-veil.on [data-a="1"]').click();
    };
    await resultTab();
    assert.equal(await fixPane(cat).getByRole("button",{name:"Зафиксировать должника"}).count(),0);
    await action("Зафиксировать должника");
    await fixPane().getByText("Должник зафиксирован",{exact:true}).waitFor();
    const journalAfter=await manualView();
    assert.equal(course(journalAfter,alice).semesters[0].locked,true);
    assert.equal(course(journalAfter,alice).semesters[0].result,null);
    assert.equal(course(journalAfter,alice).semesters[0].test_grade,3);
    assert.deepEqual(course(journalAfter,alice).semesters[1],course(journalBefore,alice).semesters[1]);
    assert.deepEqual(course(journalAfter,alice,otherSubject),course(journalBefore,alice,otherSubject));
    assert.deepEqual(course(journalAfter,bob),course(journalBefore,bob));
    assert.deepEqual(journalAfter.students.map(s=>s.cells),journalBefore.students.map(s=>s.cells));
    assert.deepEqual(fs.readFileSync(oldFile),bytes);
    const newExport=await exportMark();
    assert.equal(newExport.text,"");
    await assert.rejects(api("journal_export",{...exportSettings,snapshot:originalExport.snapshot,path:oldFile}),/Журнал изменился/);
    assert.deepEqual(fs.readFileSync(oldFile),bytes);
    await api("journal_export",{...exportSettings,snapshot:newExport.snapshot,path:path.join(temp,"новый отчёт.xlsx")});
    // Повторная команда/отказ не перезаписывают последнее действие для «Отменить».
    await assert.rejects(api("journal_attestation_fix",target),/уже сохранена/);
    await assert.rejects(api("journal_attestation_fix",{...target,student:cat}),/Нет долгов по работам/);
    assert.equal((await api("undo")).undone,"изменение статуса должника");
    assert.equal((await manualResult()).result,"+");
    await api("journal_attestation_fix",target);
    await page.goto("about:blank");
    await source.stop();
    source=await server(temp);
    assert.equal((await manualResult()).locked,true);
    await resultTab();
    await action("Снять фиксацию");
    await fixPane().getByRole("button",{name:"Зафиксировать должника"}).waitFor();
    assert.equal((await manualResult()).result,"+");
    await closeAttestation();
    await api("journal_attestation_fix",target);
    for(const code of debtWorks.slice(0,3)) await save(alice,code,4);
    assert.equal((await manualResult()).debts,1);
    assert.equal((await manualResult()).result,null);
    await save(alice,debtWorks[3],4);
    assert.equal((await manualResult()).debts,0);
    assert.equal((await manualResult()).result,"+");
    assert.equal((await exportMark()).text,"+");
    assert.deepEqual(fs.readFileSync(oldFile),bytes);
    assert.deepEqual(errors,[]);
    console.log("OK: аттестация в журнале, 1/2 семестра, автомат, итоговые тесты, долги и пересдача после перезапуска.");
  } finally {
    await browser?.close();
    await close();
    fs.rmSync(temp,{recursive:true,force:true});
  }
})().catch(error=>{console.error(error);process.exitCode=1;});
