// Проверка реальной очереди, журнал JSON/SQLite и локальная модель с задержкой.
// Все работы, имена, данные, файлы и запросы синтетические.
"use strict";
const assert=require("node:assert/strict"), fs=require("node:fs"), os=require("node:os"), path=require("node:path"), http=require("node:http");
const {once}=require("node:events"), {chromium}=require("playwright");
const root=fs.mkdtempSync(path.join(os.tmpdir(),"pv-concurrent-journal-"));
const pool=require("./audit_smoke_server")();
let browser,release,entered;
const model=http.createServer(async(req,res)=>{
  res.setHeader("Content-Type","application/json");
  res.setHeader("Connection","close");
  if(req.method!=="POST")return res.end(JSON.stringify({data:[{id:"sample"}]}));
  for await (const _ of req) {}
  if(entered){await new Promise(resolve=>{release=resolve;const ready=entered;entered=null;ready();});}
  const grade={grade:3,variant:"1",summary:"Учебная проверка.",completeness:100,tasks:[{n:"1",status:"верно",comment:"Ответ проверен."}],ai_detected:false,ai_confidence:0,ai_evidence:[],errors:[],rubric:[]};
  res.end(JSON.stringify({choices:[{finish_reason:"stop",message:{content:JSON.stringify(grade)}}]}));
});
(async()=>{
  model.listen(0,"127.0.0.1");await once(model,"listening");
  browser=await chromium.launch({executablePath:process.env.CHROMIUM ||process.env.PV_CHROMIUM ||undefined});
  for(const backend of ["json","sqlite"]){
    const dir=path.join(root,backend);fs.mkdirSync(dir);
    const home=path.join(dir,"profile"), {api,base,stop}=await pool.server(home);
    const group="Пробная группа",student="Условный Студент",sem="1 семестр 2026/27",year="2026/2027";
    const file=path.join(dir,student+".txt"),task=path.join(dir,"ПР1.txt");
    fs.writeFileSync(file,"Вариант 1\nОтвет: 2+2=4. Проверка сложения выполнена.");fs.writeFileSync(task,"Вариант 1\nЗадание 1. Вычислите 2+2.");
    await api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},journal_auto:false,sound:false,animations:false,providers:[{id:"lmstudio",kind:"lmstudio",name:"Учебная модель",base_url:"http://127.0.0.1:"+model.address().port+"/v1",model:"sample",num_ctx:8192}],active_provider:"lmstudio"}});
    if(backend==="sqlite")assert.equal((await api("journal_storage_switch",{target:"sqlite",confirmed:true})).backend,backend);
    await api("group_save",{name:group,program:""});
    await api("journal_roster",{group,names:[student]});
    const sets=(await api("add_paths",{kind:"tasks",paths:[task]})).sets;
    const set=sets.find(x=>x.code==="ПР1"); assert.ok(set);
    const work=(await api("add_paths",{kind:"works",paths:[file],group,assignment:set.id})).works.find(x=>x.path===file);assert.ok(work);
    for(const code of ["ПР1","Пропуск"])await api("journal_topic",{group,code,topic:{kind:"work",issued:"2020-01-01",deadline:"2020-01-02T00:00",semester:sem}});
    await api("journal_lessons_add",{group,dates:[{date:"2026-02-01"},{date:"2026-02-02"}]});
    const page=await browser.newPage({viewport:{width:1250,height:850},reducedMotion:"reduce"}),errors=[];
    page.setDefaultTimeout(15000);page.on("pageerror",e=>errors.push(e.message));
    await page.goto(base);await page.locator("#view .page-head").waitFor();
    const waiting=new Promise(resolve=>entered=resolve);
    const ids=[work.id],proof=(await api("check_privacy",{action:"start_check",ids})).proof;
    await api("start_check",{ids,privacy_proof:proof});await Promise.race([waiting,new Promise((_,reject)=>setTimeout(()=>reject(Error("Нет запроса модели")),10000).unref())]);
    await page.waitForFunction(()=>S.run.running);
    await page.click('[data-view="journal"]');
    await page.locator(".lock-banner").filter({hasText:"Проверка идёт в фоне"}).waitFor();
    const cell=page.locator('.jt td.cell[data-c="ПР1"][data-s="'+student+'"]');
    await cell.click();await page.click('#jc [data-g="5"]');await page.fill("#jcCom","Решение преподавателя");await page.click("#jcSave");
    await page.waitForFunction(()=>!document.querySelector("#drawer.on"));
    const getCell=async code=>(await api("journal")).groups.find(g=>g.name===group).students.find(s=>s.name===student).cells[code];
    assert.equal((await getCell("ПР1")).raw,5);assert.equal((await getCell("ПР1")).comment,"Решение преподавателя");
    assert.ok(await page.evaluate(()=>S.run.running));
    await api("journal_group_rule",{group,rule:{kind:"exam",academic_year:year,semesters:[{semester:sem,auto:false}]},previous:null});
    await api("journal_group_grade",{group,student,subject:"",semester:sem,academic_year:year,kind:"exam",grade:5});
    const result=async()=>(await api("journal")).groups.find(g=>g.name===group).students.find(s=>s.name===student).attestations.find(a=>!a.subject).semesters[0].manual_grade;
    assert.equal(await result(),5);
    const exportOpts={group,format:"xlsx",parts:["grades"]};
    const preview=await api("journal_preview",exportOpts);
    assert.ok(preview.snapshot);
    const sheet=path.join(dir,"Учебный журнал.xlsx"),studentDoc=path.join(dir,"Сводка.docx");
    await api("journal_export",{...exportOpts,path:sheet,snapshot:preview.snapshot});
    await api("journal_student_report",{group,student,path:studentDoc});
    for(const p of [sheet,studentDoc])assert.equal(fs.readFileSync(p).subarray(0,2).toString(),"PK");
    await assert.rejects(api("journal_export",{...exportOpts,path:file}),/исходный файл|существующие файлы/);
    await assert.rejects(api("journal_export",{...exportOpts,path:path.join(home,"journal-new.xlsx")}),/служебной папки/);
    assert.match(fs.readFileSync(file,"utf8"),/2\+2=4/);
    // View-only look settings do not change checking config.
    await api("set_settings",{settings:{theme:"midnight",chat_layout:"window"}});
    assert.equal((await api("state",{})).settings.chat_layout,"window");
    await assert.rejects(api("set_settings",{settings:{journal_auto:true}}),/автозаписи/);
    const fill={target:"journal_fill",params:{group,codes:["Пропуск"],grade:2}};
    const plan=await api("operation_preview",fill);
    await api("journal_set",{group,student,code:"ПР1",grade:4,comment:"Обновлённое решение преподавателя"});
    await assert.rejects(api("operation_apply",{...fill,revision:plan.revision}),/Повторите разбор/);
    const next=await api("operation_preview",fill);
    const changed=await api("operation_apply",{...fill,revision:next.revision});
    assert.ok(changed.operation_id);assert.equal((await getCell("Пропуск")).raw,2);
    // Dangerous alternatives must fail before any file/session/roster change.
    for(const [method,p] of [["journal_add",{}],["journal_roster",{group,names:["Другой студент"]}],["journal_storage_switch",{target:backend==="json"?"sqlite":"json",confirmed:true}],["journal_import_xlsx",{dry:false,path:sheet}],["operation_preview",{target:"rubric_set",params:{}}],["operation_apply",{target:"journal_roster",params:{group,names:[]},revision:next.revision}],["operation_restore",{id:changed.operation_id}],["backup_restore",{name:"2000-01-01"}],["undo",{}],["set_work_assignment",{id:work.id,assignment:""}],["report_preview",{}],["export_all",{path:path.join(dir,"full.proverka")}]]){
      await assert.rejects(api(method,p),/проверя|проверк/);
    }
    const beforeMark=(await api("journal")).groups.find(g=>g.name===group).students.find(s=>s.name===student).att;
    await api("journal_marks",{group,marks:[{student,date:"2026-02-01",mark:"н"}]});
    assert.ok(fs.existsSync(path.join(home,"undo","journal-only")));
    assert.ok(!fs.existsSync(path.join(home,"undo","session.json")));
    assert.ok(!fs.existsSync(path.join(home,"undo","settings.json")));
    assert.ok(fs.existsSync(path.join(home,"undo","journal-after")));
    release();release=null;
    await page.waitForFunction(()=>!S.run.running);
    const finished=(await api("state")).works.find(w=>w.id===work.id).outcome;
    assert.equal(finished.status,"done");
    assert.equal((await getCell("ПР1")).raw,4);
    assert.equal((await getCell("ПР1")).comment,"Обновлённое решение преподавателя");
    assert.equal(await result(),5);
    assert.equal((await api("state")).settings.journal_auto,false);
    await api("undo");
    assert.deepEqual((await api("state")).works.find(w=>w.id===work.id).outcome,finished);
    assert.deepEqual((await api("journal")).groups.find(g=>g.name===group).students.find(s=>s.name===student).att,beforeMark);
    await api("operation_restore",{id:changed.operation_id});
    assert.equal((await getCell("Пропуск"))?.raw??null,null);
    assert.deepEqual((await api("state")).works.find(w=>w.id===work.id).outcome,finished);
    await page.close();
    assert.deepEqual(errors,[]);
    if(backend==="json"){
      // A second process can change saved grades. Undo must compare the original JSON digest under lock.
      const sameMark={group,marks:[{student,date:"2026-02-02",mark:"н"}]};
      await api("journal_marks",sameMark);
      const other=await pool.server(home);
      // Core::new tidies old undo. Create a fresh no-op snapshot after both windows are open.
      await api("journal_marks",sameMark);
      assert.ok(fs.existsSync(path.join(home,"undo","journal-after")));
      await other.api("journal_set",{group,student,code:"ПР1",grade:5,comment:"Другая копия окна"});
      await assert.rejects(api("undo"),/другим окном|изменён|изменился/);
      const otherCell=(await other.api("journal")).groups.find(g=>g.name===group).students.find(s=>s.name===student).cells["ПР1"];
      assert.equal(otherCell.raw,5);assert.equal(otherCell.comment,"Другая копия окна");
      await other.stop();
    }
    await stop();
    const reloaded=await pool.server(home);
    assert.equal((await reloaded.api("state")).works.find(w=>w.path===file).outcome.status,"done");
    const grade=(await reloaded.api("journal")).groups.find(g=>g.name===group).students.find(s=>s.name===student).cells["ПР1"].raw;
    assert.equal(grade,backend==="json"?5:4);
    await reloaded.stop();
    console.log("OK",backend,"— parallel UI grade, snapshot exports, guarded mass operation, attendance-only undo and preserved grading result after restart");
  }
})().catch(err=>{console.error(err);process.exitCode=1;}).finally(async()=>{release?.();await browser?.close();await pool.close();model.close();fs.rmSync(root,{recursive:true,force:true});});
