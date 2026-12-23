// Real passport controller and user controls; synthetic files and loopback model.
"use strict";
const assert=require("node:assert/strict"), fs=require("node:fs"), os=require("node:os"), path=require("node:path"),http=require("node:http");
const {once}=require("node:events"),{chromium}=require("playwright");
(async()=>{
  const tmp=fs.mkdtempSync(path.join(os.tmpdir(),"pv-passport-ci-")),servers=require("./audit_smoke_server")(), requests=[];
  const fake=http.createServer(async(req,res)=>{
    res.setHeader("Content-Type","application/json");
    if(req.method!=="POST") return res.end('{"data":[]}');
    let body="";for await(const s of req)body+=s;
    const call=JSON.parse(body);requests.push(call);
    const invalid=call.messages.some(m=>String(m.content).includes("CASE_NOSCHEMA"));
    const data={variant:"1",grade:4,completeness:100,tasks:[{n:"1",status:"верно",comment:"Сверено."}],
      ai_detected:false,ai_evidence:[],ai_confidence:0,rubric:[],errors:[],summary:"Пример проверки."};
    if(invalid)data.tasks[0].status="не из схемы";
    res.end(JSON.stringify({choices:[{finish_reason:"stop", message:{role:"assistant",content:JSON.stringify(data)}}]}));
  });
  let browser;
  try {
    fake.listen(0,"127.0.0.1");await once(fake,"listening");
    const {base,api}=await servers.server(path.join(tmp,"profile"));
    await api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},sound:false,animations:false,active_provider:"p",
      providers:[{id:"p",kind:"openai",name:"Тестовый провайдер",model:"passport-test",structured:true,base_url:"http://127.0.0.1:"+fake.address().port+"/v1",retries:0}]}});
    const write=(name,body)=>{const f=path.join(tmp,name);fs.writeFileSync(f,body);return f;};
    await api("add_paths",{kind:"tasks",paths:[write("ПР1.txt","Вариант 1\nПосчитайте сумму."),write("Ответы ПР1.txt","Вариант 1\nОтвет: 5.")]});
    const code=(await api("state")).sets[0].id,subject="Тестовая дисциплина",teacher=[2,3,4,5,4,2];
    await api("set_settings",{settings:{subjects:[subject],set_subjects:{[code]:subject}}});
    for(const [i,grade] of teacher.entries()){
      const a=await api("add_paths",{kind:"works",paths:[write("Демо "+i+" Вариант 1.txt","Вариант 1. Мой результат "+i+(i===5?" CASE_NOSCHEMA":"."))],code,group:"Тестовая"});
      await api("set_override",{id:a.added_ids[0],grade});
    }
    const before=(await api("state")).works.map(w=>[w.id,w.outcome.final_grade]);
    browser=await chromium.launch();
    const page=await browser.newPage({viewport:{width:1250,height:850},reducedMotion:"reduce"}),errs=[];
    page.on("pageerror",e=>errs.push(e.message));page.setDefaultTimeout(16000);
    await page.goto(base);await page.locator('[data-view="model"]').click();await page.locator('[data-fold="validation"] > summary').click();
    await page.click("#labSelect");await page.click("#labAdd");await page.locator('[data-lab-tab="gold"]').filter({hasText:"6"}).waitFor();
    await page.locator('[data-lab-tab="passport"]').click();await page.click("#labStart");
    await page.getByText("95 % интервалы по работам",{exact:true}).waitFor();
    assert.match(await page.locator("#labBody").innerText(),/Малая выборка/);
    const run=(await api("validation_state")).runs.at(-1),ci=run.a.bootstrap;
    assert.equal(run.total,6);assert.equal(run.failed,1);assert.equal(ci.n,5);assert.equal(ci.resamples,2000);
    assert.ok(ci.mae.low<=run.a.mae&&run.a.mae<=ci.mae.high);
    assert.equal(run.rows.filter(r=>r.error).length,1);assert.match(run.rows.find(r=>r.error).error,/\$\.tasks\[0\]\.status/);
    assert.ok(run.rows.every(r=>r.confidence==null));assert.equal(requests.length,12);
    assert.ok(requests.every(q=>q.response_format.json_schema.schema.properties.rubric.items.properties.confidence.maximum===1));
    const file=path.join(tmp,"Паспорт.docx");page.once("dialog", d=>d.accept(file));await page.click("#labDoc");
    await page.getByText("Отчёт о валидации",{exact:true}).first().waitFor();
    assert.ok(fs.statSync(file).size>500);
    assert.deepEqual((await api("state")).works.map(w=>[w.id,w.outcome.final_grade]),before);assert.deepEqual(errs,[]);
    console.log("Паспорт: 6 работ × 2 прогона; неверный статус не засчитан, n=5, 2000 повторных выборок, DOCX; журнал не изменился.");
  } finally {await browser?.close();await servers.close();if(fake.listening)await new Promise(r=>fake.close(r));fs.rmSync(tmp,{force:true,recursive:true});}
})().catch(e=>{console.error(e);process.exitCode=1;});
