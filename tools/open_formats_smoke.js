// Test the same intake, viewer and grading request used by the desktop UI.
// Fake provider is local; it records exactly the payload without making network calls outside this test.
"use strict";
const fs=require("node:fs"),path=require("node:path"),os=require("node:os"),http=require("node:http");
const assert=require("node:assert/strict"),{once}=require("node:events");
const {chromium}=require("playwright"),testServers=require("./audit_smoke_server");
(async()=>{
  const temp=fs.mkdtempSync(path.join(os.tmpdir(),"pv-open-formats-"));
  const fixtures=path.join(__dirname,"fixtures","open-formats");
  const task=path.join(temp,"ПР1.rtf"), sheet=path.join(temp,"ПР1 Лесовиков Мирон.ods"), deck=path.join(temp,"ПР1 Лесовиков Мирон приложение.odp");
  const originals=[["assignment.rtf",task],["calculation.ods",sheet],["conclusion.odp",deck]];
  for(const [src,dest] of originals)fs.copyFileSync(path.join(fixtures,src),dest);
  const ts=testServers(),calls=[],errors=[];
  const fake=http.createServer(async(req,res)=>{
    res.setHeader("Content-Type","application/json");res.setHeader("Connection","close");
    if(req.method!=="POST")return res.end('{"data":[]}');
    let body="";for await(const s of req)body+=s;calls.push(JSON.parse(body));
    const result={grade:5,completeness:100,summary:"Тест.",tasks:[{n:"1",status:"верно",comment:"Проверено"}],ai_detected:false,ai_confidence:0,ai_evidence:[],errors:[],rubric:[],variant:""};
    res.end(JSON.stringify({choices:[{finish_reason:"stop",message:{role:"assistant",content:JSON.stringify(result)}}]}));
  });
  let browser;
  try{
    fake.listen(0,"127.0.0.1");await once(fake,"listening");
    const {api,base}=await ts.server(path.join(temp,"профиль"));
    await api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},providers:[{id:"odf",kind:"openai",name:"Тест",model:"openformat-test",base_url:"http://127.0.0.1:"+fake.address().port+"/v1",retries:0}],active_provider:"odf",sound:false,animations:false,cache_results:false,concurrency:1,double_check:{enabled:false}}});
    const group="Тест-1",params={group,names:["Лесовиков Мирон"]};const plan=await api("operation_preview",{target:"journal_roster",params});
    await api("operation_apply",{target:"journal_roster",params,revision:plan.revision});
    for(const [,file] of originals){
      const m=await api("doc_view",{path:file});assert.equal(m.editable,false);assert.ok(m.note);
      await assert.rejects(api("doc_save",{path:file,edits:{}}),/только для просмотра/iu);
    }
    const csv=path.join(temp,"Проверка.csv"),tsv=path.join(temp,"Проверка.tsv");
    fs.writeFileSync(csv,'Позиция;Цена\n"Чай; листовой";75\n');
    fs.writeFileSync(tsv,'Студент\tБалл\nОбразец\t5\n');
    for(const [f,v] of [[csv,"Чай; листовой"],[tsv,"Образец"]]){
      const table=await api("doc_view",{path:f});assert.equal(table.sheets[0].cells.A2.v,v);

    }
    const csvIngest=await api("intake_plan",{kind:"works",paths:[csv,tsv],group});assert.deepEqual(csvIngest.rows.map(r=>r.kind),["excel","excel"]);
    const bad=path.join(temp,"битый.rtf");fs.writeFileSync(bad,"не RTF");
    const invalid=await api("add_paths",{kind:"works",paths:[bad],free_check:true,group});assert.equal(invalid.added_ids.length,0);assert.ok(invalid.errors.length);
    browser=await chromium.launch({executablePath:process.env.CHROMIUM || process.env.PV_CHROMIUM || undefined});
    const p=await browser.newPage({viewport:{width:1120,height:800},reducedMotion:"reduce"});p.setDefaultTimeout(15000);
    p.on("pageerror",e=>errors.push(e.message));await p.goto(base);await p.locator("#app .page-head").waitFor();
    async function pick(kind,file){p.once("dialog",d=>d.accept(file));await p.locator('[data-pick="'+kind+'"][data-dir="0"]').click();}
    const shot=async(name)=>{if(process.env.PV_FORMAT_SHOTS){fs.mkdirSync(process.env.PV_FORMAT_SHOTS,{recursive:true});await p.locator("#toasts .toast").first().waitFor({state:"detached",timeout:10000});await p.screenshot({path:path.join(process.env.PV_FORMAT_SHOTS,name+".png")});}};
    await p.click('[data-view="tasks"]');await pick("tasks",task);
    await p.waitForFunction(()=>S.state.tasks.length===1 && S.state.sets.length===1);
    await p.locator("[data-view-doc]").first().click();const d=p.getByRole("dialog",{name:path.basename(task)});
    assert.match(await d.locator(".lo-paper").innerText(),/Рассчитайте стоимость партии/);
    assert.ok(await d.locator(".lo-paper table td").count()>=4);await shot("rtf");await p.keyboard.press("Escape");await d.waitFor({state:"detached"});
    const code=(await api("state")).sets[0].id;
    const rows=(await api("intake_plan",{kind:"works",paths:[sheet,deck],group,code})).rows;
    assert.deepEqual(rows.map(x=>x.kind).sort(),["excel","powerpoint"]);
    await p.click('[data-view="works"]');await p.selectOption("#addGroup",group);await p.selectOption("#addAssignment",code);await pick("works",sheet);
    await p.waitForFunction(()=>S.state.works.length===1);
    const id=(await api("state")).works[0].id;
    await p.locator('tr[data-id="'+id+'"] [data-view-doc]').click();
    const sd=p.getByRole("dialog",{name:path.basename(sheet)});
    const c=sd.locator('.dv-grid td[data-ref="C2"]');assert.equal(await c.innerText(),"87.5");await c.click();assert.equal(await sd.locator("#dvFx").inputValue(),"of:=[.A2]*[.B2]");await shot("ods");
    await sd.getByRole("button",{name:"Сверка",exact:true}).click();
    assert.equal(await sd.locator('.dv-grid td[data-ref="A1"]').innerText(),"Контрольная партия");
    await p.keyboard.press("Escape");await sd.waitFor({state:"detached"});
    const add=await api("add_paths",{kind:"works",paths:[deck],group,code});assert.equal(add.added_ids.length,1);const addedTables=[];
    for(const f of [csv,tsv]){const next=await api("add_paths",{kind:"works",paths:[f],group,code});assert.equal(next.added_ids.length,1);addedTables.push(next.added_ids[0]);}
    await api("merge_works",{ids:[id,add.added_ids[0],...addedTables]});
    await p.reload();await p.click('[data-view="check"]');await p.click("#runBtn");
    await p.waitForFunction(()=>!S.run.running && works().length===1 && works()[0].outcome.status==="done");
    const data=calls.find(c=>c.model==="openformat-test").messages.filter(m=>m.role==="user").map(m=>m.content).join("\n");
    for(const s of ["Рассчитайте стоимость партии","C2: of:=[.A2]*[.B2]; сохранённое значение: 87.5","Стоимость проверена.","A2: Чай; листовой","A2: Образец"])assert.ok(data.includes(s),s);
    await p.locator('.q-item[data-id="'+id+'"] .q-name').click();await p.locator("#drawer.on #wkFile").selectOption("1");
    const dr=p.locator("#drawer.on");await dr.locator(".lo-paper").waitFor();assert.match(await dr.locator(".lo-paper").innerText(),/Ход вычисления/);
    await dr.getByRole("combobox",{name:"Выбрать слайд"}).selectOption("1");
    assert.match(await dr.locator(".lo-paper").innerText(),/Стоимость проверена/);
    if(process.env.PV_FORMAT_SHOTS){
      await dr.locator("#wkExpand").click();
      const dlg=p.getByRole("dialog",{name:path.basename(deck)});
      await dlg.getByRole("combobox",{name:"Выбрать слайд"}).selectOption("0");
      await dlg.locator(".lo-paper").waitFor();await shot("odp");
    }
    for(const [src,dest]of originals)assert.deepEqual(fs.readFileSync(dest),fs.readFileSync(path.join(fixtures,src)));
    assert.deepEqual(errors,[]);console.log("RTF/ODS/ODP: импорт, просмотр, переключение и фактический запрос проверки; CSV/TSV: выбор, сетка и адреса ячеек в том же запросе. Оригиналы неизменны.");
  }finally{await browser?.close();await ts.close();if(fake.listening)await new Promise(r=>fake.close(r));fs.rmSync(temp,{recursive:true,force:true});}
})().catch(err=>{console.error(err);process.exitCode=1;});
