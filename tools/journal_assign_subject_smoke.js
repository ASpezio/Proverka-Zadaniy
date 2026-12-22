"use strict";
// Real UI and backend; isolated temporary profiles only.
const assert=require("node:assert/strict"), fs=require("node:fs"), os=require("node:os"), path=require("node:path");
const { chromium }=require("playwright");
(async () => {
  const dir=fs.mkdtempSync(path.join(os.tmpdir(),"pv-assign-subject-"));
  const servers=require("./audit_smoke_server")(); let browser;
  try {
    const {api:call,base}=await servers.server(dir), group="Группа А", second="Группа Б", student="Студент 01", target="Информатика", term1="1 семестр", term2="2 семестр";
    // Use one calendar day for fixture API calls and the UI, even around midnight.
    const api=(method,params={})=>call(method,{...params,tz:0});
    const apply=async(method,params)=>{const p=await api("operation_preview",{target:method,params});return api("operation_apply",{target:method,params,revision:p.revision});};
    await api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},animations:false}});
    for(const g of [group,second])await apply("journal_roster",{group:g,names:[student]});
    const add=async(g,label,subject,semester,grade,kind="work")=>{
      const view=await api("journal_topic",{group:g,code:label,action:"set",create_only:true,topic:{kind,subject,semester}});
      const key=view.groups.find(x=>x.name===g).topics.find(x=>x.code_label===label&&x.subject===subject&&x.semester===semester).code;
      await api("journal_set",{group:g,student,code:key,grade,comment:"Комментарий "+grade});return key;
    };
    const a=await add(group,"ПР1","",term1,4.5), b=await add(group,"Тест","",term2,1.2,"test");
    const z=await add(group,"Конфликт","",term1,3), named=await add(group,"Конфликт",target,term1,4), other=await add(second,"ПР1","",term1,5);
    const rd=async(g,filters={})=>(await api("journal",filters)).groups.find(x=>x.name===g);
    const original=await rd(group), beforeCells=original.students[0].cells, otherBefore=(await rd(second)).students[0].cells[other];
    browser=await chromium.launch();
    const page=await browser.newPage({timezoneId:"UTC",viewport:{width:1366,height:900},reducedMotion:"reduce"});page.setDefaultTimeout(7500);
    const errors=[];page.on("pageerror",e=>errors.push(e.message));
    await page.goto(base);await page.locator('[data-view="journal"]').click();await page.locator('[data-g="'+group+'"]').click();
    // Current subject filter must not hide unassigned columns from the assignment dialog.
    await page.locator("#jfSub").selectOption(target);await page.locator("#jSubjectMap").click();
    await page.locator("#jsmSubject").fill(target);await page.locator("#jsmAll").check();
    assert.equal(await page.locator("[data-jsm-code]:checked").count(),3);
    await page.locator("#jsmSave").click();await page.getByText(/Ничего не перенесено/).last().waitFor();
    assert.deepEqual((await rd(group)).students[0].cells,beforeCells);
    assert.equal((await rd(group)).topics.find(t=>t.code===a).subject,"");
    await page.locator('[data-jsm-code="'+z+'"]').uncheck();
    await page.locator("#jsmSave").click(); await page.locator('.ask-veil.on [data-a="1"]').click();
    await page.locator("#jsmSave").waitFor({state:"detached"});
    const fin=await rd(group);assert.deepEqual(fin.students[0].cells,beforeCells);
    for(const [key,subject,term] of [[a,target,term1],[b,target,term2],[z,"",term1],[named,target,term1]]) {
      const t=fin.topics.find(x=>x.code===key);assert.equal(t.subject,subject);assert.equal(t.semester,term);
    }
    const fg=await rd(group,{f_subject:target,f_semester:term2});assert.deepEqual(fg.codes,[b]);assert.equal(fg.students[0].cells[b].raw,1.2);
    assert.deepEqual((await rd(second)).students[0].cells[other],otherBefore);assert.equal((await rd(second)).topics[0].subject,"");
    const hist=(await api("operation_history")).list.find(x=>x.title==="Назначение предмета столбцам");
    assert.ok(hist?.can_restore);await api("operation_restore",{id:hist.id});assert.deepEqual((await rd(group)).topics,original.topics);
    assert.deepEqual(errors,[]);console.log("PASS subject assignment: group, arbitrary selection, atomic conflict, two semesters, raw grades/comments, undo");
  } finally {if(browser) await browser.close();await servers.close();fs.rmSync(dir,{recursive:true,force:true});}
})().catch(e=>{console.error(e);process.exitCode=1;});
