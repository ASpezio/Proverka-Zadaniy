// Проверяет реальные кнопки и расчёт ядра на временном журнале.
"use strict";
const {chromium} = require("playwright");
const assert = require("node:assert/strict");
const fs = require("node:fs"), path = require("node:path"), os = require("node:os");
(async () => {
  const temp=fs.mkdtempSync(path.join(os.tmpdir(),"pv-auto-source-")), servers=require("./audit_smoke_server")();
  let browser;
  try {
    const {api,base}=await servers.server(temp);
    const group="Тестовая", subject="Информатика", student="Пример А", s1="1 семестр 2024/25", s2="2 семестр 2024/25";
    await api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},sound:false,animations:false,subjects:[subject]}});
    const params={group,names:[student]}, target="journal_roster";
    const {revision}=await api("operation_preview",{target,params});
    await api("operation_apply",{target,params,revision});
    const add=async(code,semester,kind,grade)=>{
      await api("journal_topic",{group,code,topic:{subject,semester,kind}});
      await api("journal_set",{group,student,code,grade});
    };
    // 15 работ со средним 64/15, 3 теста со средним 13/3. По всем: 77/18 = 4,28; по двум категориям: 4,30.
    for(let i=1;i<=15;i++) await add("ПР"+i,s1,"work",i<=4 ? 5 : 4);
    for(let i=1;i<=3;i++) await add("Т"+i,s1,"test",i===1 ? 5 : 4);
    await add("ПР16",s2,"work",3);
    await api("journal_calcs",{group,calcs:[{name:"Моя формула",expr:"работы",digits:2,as_grade:false}]});
    await api("journal_averages",{group,averages:[{name:"Только ПР1",codes:["ПР1"]}]});
    const getTerm=async(i=0)=>(await api("journal",{f_subject:subject})).groups.find(g=>g.name===group).students[0].attestation.semesters[i];
    browser=await chromium.launch();
    const page=await browser.newPage({viewport:{width:1250,height:840},reducedMotion:"reduce"}), errors=[];
    page.setDefaultTimeout(9000); page.on("pageerror",e=>errors.push(e.message));
    await page.goto(base); await page.locator('[data-view="journal"]').click();
    const modal=page.locator(".at-modal");
    const open=async()=>{await page.click("#jAttestation");await modal.locator("#atSubject").selectOption(subject);};
    const save=async()=>{
      await modal.locator("#atSave").click();await page.locator('.ask-veil.on [data-a="1"]').click();
      await modal.locator(".at-scroll").waitFor();
    };
    const close=async()=>{await modal.locator("#atClose").click();await modal.waitFor({state:"detached"});};
    const src=i=>modal.locator("#atSource"+i);
    const displayed=i=>modal.locator(".at-source-result").nth(i).innerText();
    await open();
    await modal.locator("#atYear").fill("2024/2025"); await modal.locator("#atCount").selectOption("2");
    await modal.locator("#atSem0").selectOption(s1);await modal.locator("#atSem1").selectOption(s2);
    await modal.locator("#atRequirement").selectOption("except_auto");await modal.locator("#atPct").fill("0");
    assert.equal(await src(0).inputValue(),"avg");
    for(const id of ["avg","works","tests","balanced","topic:ПР1","calc:Моя формула","own:Только ПР1"])
      assert.ok(await src(0).locator("option").evaluateAll((opts,id)=>opts.some(x=>x.value===id),id));
    assert.equal(await src(1).locator('option[value="topic:ПР1"]').count(),0);
    await modal.locator("#atMode").selectOption("cumulative");
    assert.equal(await src(1).locator('option[value="topic:ПР1"]').count(),1);
    await modal.locator("#atMode").selectOption("separate");
    await modal.locator("#atTest0").selectOption("Т1");
    assert.equal(await src(0).locator('option[value="topic:Т1"]').count(),0);
    await modal.locator("#atTest0").selectOption("");
    await src(1).selectOption("works"); await modal.locator("#atAuto1").uncheck();assert.ok(await src(1).isDisabled());
    await modal.locator("#atAuto1").check();assert.equal(await src(1).inputValue(),"works");
    await save();assert.match(await displayed(0),/4,28/);assert.equal((await getTerm()).eligible,false);
    await modal.locator("#atRules").click();await src(0).selectOption("balanced");await save();
    assert.match(await displayed(0),/работам и тестам.*4,30/i);assert.equal((await getTerm()).automatic,true);
    assert.equal((await getTerm(1)).eligible,false);assert.equal((await getTerm(1)).auto_source,"works");
    await close();await open();assert.equal(await src(0).inputValue(),"balanced");assert.equal(await src(1).inputValue(),"works");
    await src(0).selectOption("topic:ПР1");await save();assert.match(await displayed(0),/ПР1.*5,00/);
    await modal.locator("#atRules").click();await src(0).selectOption("own:Только ПР1");await save();assert.match(await displayed(0),/Только ПР1.*5,00/);
    await modal.locator("#atRules").click();await src(0).selectOption("calc:Моя формула");await save();
    assert.match(await displayed(0),/Моя формула.*4,27/);assert.equal((await getTerm()).eligible,false);
    await close();await api("journal_calcs",{group,calcs:[]});await open();
    assert.equal(await src(0).inputValue(),"calc:Моя формула");assert.match(await src(0).locator("option:checked").innerText(),/недоступен/);
    await modal.locator("#atResults").click();assert.match(await displayed(0),/нет значения/);
    assert.equal((await getTerm()).eligible,false);assert.equal((await getTerm()).auto_source_value,null);
    assert.deepEqual(errors,[]); console.log("PASS automatic-credit source: pooled 4.28 vs balanced 4.30, separate semesters, custom average/formula, missing column and persistence");
  } finally {await browser?.close();await servers.close();fs.rmSync(temp,{recursive:true,force:true});}
})().catch(e=>{console.error(e);process.exitCode=1;});
