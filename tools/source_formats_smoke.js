// Source -> inbox -> viewer & a real request to a loopback-only fake grading provider.
// cargo build --manifest-path tools/devserver/Cargo.toml && PV_BUILD=debug node tools/source_formats_smoke.js
"use strict";
const assert=require("node:assert/strict"), fs=require("node:fs"), os=require("node:os"), path=require("node:path"),http=require("node:http");
const {once}=require("node:events"), {chromium}=require("playwright"), testServers=require("./audit_smoke_server");
(async()=>{
  const tmp=fs.mkdtempSync(path.join(os.tmpdir(),"pv-source-")),works=path.join(tmp,"сдача");
  fs.mkdirSync(works);
  const samples=new Map(Object.entries({
    py:"if ready:\n    print('PY_MARK')",js:"function answer() {\n    return 'JS_MARK';\n}",ts:"const marker: string = 'TS_MARK';",
    c:'const char *marker = "C_MARK";',cpp:'auto marker = "CPP_MARK";',cs:'class Note { const string S = "CS_MARK"; }',
    java:'class Note { static String s = "JAVA_MARK"; }',pas:"begin\n    writeln('PAS_MARK');\nend.",sql:"SELECT\n    'SQL_MARK' AS marker;",
    json:'{\n    "source": "JSON_MARK"\n}',xml:'<item>XML_MARK</item>',css:".sample::before {\n    content: 'CSS_MARK';\n}",
    html:'<h1>HTML_MARK</h1><p>Разметка</p><img src="https://invalid.invalid/passive-probe" alt="Рисунок">',
    ipynb:JSON.stringify({nbformat:4,nbformat_minor:5,cells:[{cell_type:"markdown",source:["# Отчёт"," (NB_TITLE)"]},{cell_type:"code",metadata:{},source:["if ok:\n","    print('IPYNB_MARK')"],outputs:[{output_type:"stream",name:"stdout",text:["NB_OUT\n"]},{output_type:"display_data",data:{"text/plain":"Сохранённый результат","text/html":"PRIVATE_RICH_DATA"} }]}]})
  }));
  function write(ext,name,text){const file=path.join(works,name+"."+ext);fs.writeFileSync(file,ext==="pas"?Buffer.concat([Buffer.from([255,254]),Buffer.from(text,"utf16le")]):Buffer.from(text));return file;}
  const files=new Map(Array.from(samples,([ext,t])=>[ext,write(ext,"Лесовиков Мирон "+ext,t)]));
  const originals=new Map(Array.from(files.values(),f=>[f,fs.readFileSync(f)]));
  const task=path.join(tmp,"ПР1.txt");fs.writeFileSync(task,"Оформите сдачу: представьте исходные файлы и текстовые результаты вычисления в ноутбуке.");
  const calls=[], server=http.createServer(async(req,res)=>{res.setHeader("Content-type","application/json");if(req.method!=="POST")return res.end('{"data":[]}');let body="";for await(const s of req)body+=s;calls.push(JSON.parse(body));
    res.end(JSON.stringify({choices:[{finish_reason:"stop",message:{role:"assistant",content:JSON.stringify({grade:5,completeness:100,summary:"Сдача прочитана.",tasks:[{n:"1",status:"верно",comment:"Материалы представлены"}],ai_detected:false,ai_confidence:0,ai_evidence:[],errors:[],rubric:[],variant:""})}}]}));});
  let browser;const servers=testServers();
  try{
    server.listen(0,"127.0.0.1");await once(server,"listening");
    const {api,base}=await servers.server(path.join(tmp,"профиль")), group="Тест-1";
    await api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},providers:[{id:"s",kind:"openai",name:"Проверка прогонов",model:"source-smoke",base_url:"http://127.0.0.1:"+server.address().port+"/v1",retries:0}],active_provider:"s",sound:false,animations:false,cache_results:false,concurrency:1,double_check:{enabled:false}}});
    const params={group,names:["Лесовиков Мирон"]},plan=await api("operation_preview",{target:"journal_roster",params});
    await api("operation_apply",{target:"journal_roster",params,revision:plan.revision});
    await api("add_paths",{kind:"tasks",paths:[task]});const code=(await api("state")).sets[0].id;
    const planned=await api("intake_plan",{kind:"works",paths:[works],group,code});
    assert.equal(planned.rows.length,files.size);
    for(const [k,file] of files){const view=await api("doc_view",{path:file});
      assert.equal(view.kind,k==="ipynb"?"notebook":k==="html"?"html":"code");
      if(k!=="ipynb")assert.equal(view.text,samples.get(k));
      else {assert.equal(view.editable,false);assert.equal(view.cells.length,2);assert.ok(!JSON.stringify(view).includes("PRIVATE_RICH_DATA"));await assert.rejects(api("doc_save",{path:file,edits:[]}));}
    }
    const bad=path.join(tmp,"не ноутбук.ipynb");fs.writeFileSync(bad,'{"cells": []}');
    await assert.rejects(api("doc_view",{path:bad}),/nbformat/);assert.equal((await api("add_paths",{kind:"works",paths:[bad],group,code})).added_ids.length,0);
    browser=await chromium.launch({executablePath:process.env.CHROMIUM ||process.env.PV_CHROMIUM||undefined});const page=await browser.newPage({viewport:{width:950,height:760},reducedMotion:"reduce"}),errors=[],requests=[];
    page.on("pageerror",e=>errors.push(e.message));page.on("request",r=>{if(r.url().includes("invalid.invalid"))requests.push(r.url());});
    await page.goto(base);await page.locator("#app .page-head").waitFor();await page.click('[data-view="works"]');
    await page.selectOption("#addGroup",group);await page.selectOption("#addAssignment",code);
    page.once("dialog",d=>d.accept(files.get("ipynb")));await page.click('[data-pick="works"][data-dir="0"]');await page.waitForFunction(()=>S.state.works.length===1);
    const id=(await api("state")).works[0].id;await page.locator('tr[data-id="'+id+'"] [data-view-doc]').click();
    const modal=page.locator(".dv-modal");await modal.locator(".dv-nb-nav select").waitFor();assert.match(await modal.locator(".dv-nb-content").innerText(),/NB_TITLE/);await modal.locator(".dv-nb-nav select").selectOption("1");
    assert.match(await modal.locator(".dv-nb-content").innerText(),/if ok:\n    print\('IPYNB_MARK'\)/);assert.match(await modal.locator(".dv-nb-content").innerText(),/NB_OUT/);
    assert.equal(await modal.locator("#dvEdit,#dvSave,#dvSaveAs").count(),0);
    await page.keyboard.press("Escape"); await modal.waitFor({state:"detached"});
    for(const [ext,file] of files)if(ext!=="ipynb"){
      const a=await api("add_paths",{kind:"works",paths:[file],group,code});assert.equal(a.added_ids.length,1,ext);
      await page.evaluate(async path=>{await openDocView(path);},file);
      if(ext==="html"){await page.frameLocator(".dv-frame").getByRole("heading",{name:"HTML_MARK"}).waitFor();assert.equal(requests.length,0);await modal.locator('[data-ctab="code"]').click();}
      await modal.locator(".dv-ta").waitFor();assert.equal(await modal.locator(".dv-ta").inputValue(),samples.get(ext));await page.keyboard.press("Escape");await modal.waitFor({state:"detached"});
      await api("merge_works",{ids:[id,a.added_ids[0]]});
    }
    const markers=[...samples.keys()].map(ext=>ext.toUpperCase()+"_MARK");
    function check(s){for(const x of [...markers,"NB_TITLE","NB_OUT","Сохранённый результат","if ready:\n    print(", "<item>XML_MARK</item>","SELECT\n    'SQL_MARK'"])assert.ok(s.includes(x),"Missing "+x);assert.ok(!s.includes("PRIVATE_RICH_DATA"));}
    check((await api("prompt_preview",{id})).user);
    await page.reload();await page.click('[data-view="check"]');await page.click("#runBtn");await page.waitForFunction(()=>!S.run.running&&works()[0]?.outcome.status==="done");
    const call=calls.find(c=>c.model==="source-smoke"&&Array.isArray(c.messages));assert.ok(call);check(call.messages.filter(m=>m.role==="user").map(m=>m.content).join("\n"));
    for(const [f,b]of originals)assert.deepEqual(fs.readFileSync(f),b);assert.deepEqual(errors,[]);assert.deepEqual(requests,[]);
    console.log("OK: 14 студенческих форматов: папка, штатный импорт, 14 предпросмотров, IPYNB по ячейкам, HTML без запросов, сохранённый код и stdout в реальном HTTP-запросе, исходники не изменены.");
  }finally{await browser?.close();await servers.close();if(server.listening)await new Promise(r=>server.close(r));fs.rmSync(tmp,{force:true,recursive:true});}
})().catch(e=>{console.error(e);process.exitCode=1;});
