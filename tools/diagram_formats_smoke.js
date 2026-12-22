// End-to-end: real diagram files -> import -> UI -> actual request to a mock
// grading provider. Run from repository root after building tools/devserver.
"use strict";
const assert=require("node:assert/strict"), fs=require("node:fs"), os=require("node:os"), path=require("node:path"),http=require("node:http");
const {once}=require("node:events"),{chromium}=require("playwright"),testServers=require("./audit_smoke_server");
(async()=>{
  const temp=fs.mkdtempSync(path.join(os.tmpdir(),"pv-diagram-formats-")), servers=testServers(),calls=[];
  const fake=http.createServer(async(req,res)=>{
    res.setHeader("Content-Type","application/json");res.setHeader("Connection","close");
    if(req.method!=="POST")return res.end('{"data":[]}');
    let body="";req.setEncoding("utf8");for await(const chunk of req)body+=chunk;
    calls.push(JSON.parse(body));
    res.end(JSON.stringify({choices:[{finish_reason:"stop",message:{role:"assistant",content:JSON.stringify({grade:5,completeness:100,summary:"Схема проверена.",tasks:[{n:"1",status:"верно",comment:"Проверено"}],ai_detected:false,ai_confidence:0,ai_evidence:[],errors:[],rubric:[],variant:""})}}]}));
  });
  let browser;
  try {
    fake.listen(0,"127.0.0.1");await once(fake,"listening");
    const {base,api}=await servers.server(path.join(temp,"profile"));
    await api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},providers:[{id:"diagrams",kind:"openai",name:"Тест",model:"diagram-test",base_url:"http://127.0.0.1:"+fake.address().port+"/v1",retries:0}],active_provider:"diagrams",cache_results:false,concurrency:1,double_check:{enabled:false},sound:false,animations:false}});
    const samples=[["algorithm.svg","SVG"],["sample.vsdx","Visio"],["sample.odg","OpenDocument Draw"],["modern.xmind","XMind"],["classic.xmind","XMind"]], files=[];
    for(const [i,[name,fmt]] of samples.entries()){
      const f=path.join(temp,String(i+1)+" "+name);
      fs.copyFileSync(path.join(__dirname,"fixtures","diagrams",name),f);
      const state=await api("add_paths",{kind:"works",paths:[f],group:"Проба",free_check:true});assert.equal(state.added_ids.length,1,JSON.stringify(state.errors));
      const id=state.added_ids[0];files.push([f,id,fmt]);const e=(await api("prompt_preview",{id})).user;for(const s of ["Принять заявку снова","В архив","Записать","Связь"])assert.ok(e.includes(s),name+" missing "+s);
      await assert.rejects(api("doc_save",{path:f,model:{kind:"drawio"}}), /просмотр/u);
    }
    browser=await chromium.launch({executablePath:process.env.CHROMIUM ||process.env.PV_CHROMIUM ||undefined});
    const p=await browser.newPage({viewport:{width:990,height:770},reducedMotion:"reduce"}),errors=[];
    p.on("pageerror",err=>errors.push(err.message));p.setDefaultTimeout(15000);
    await p.goto(base);await p.locator("#app .page-head").waitFor();await p.click('[data-view="works"]');
    for(const [f,id,fmt] of files){
       const opener=p.locator('tr[data-id="'+id+'"] [data-view-doc]');await opener.click();const m=p.getByRole("dialog",{name:path.basename(f)});
       await m.locator(".drawio-stage").waitFor();assert.ok((await m.locator("#dvSub").textContent()).includes(fmt));
       if(fmt==="SVG"){const img=m.locator(".drawio-stage img");await img.waitFor();await img.evaluate(i=>i.decode());assert.ok(await img.evaluate(i=>i.naturalWidth>0));}
       else {assert.ok((await m.locator(".drawio-stage svg").textContent()).includes("Принять заявку снова"));}
       await m.locator(".drawio-info summary").click();assert.ok((await m.locator(".drawio-index").textContent()).includes("Записать"));
       if(fmt==="Visio"){await m.locator(".drawio-pages").selectOption({label:"Финиш"});assert.ok((await m.locator(".drawio-stage svg").textContent()).includes("Результат принят"));}
       if(process.env.PV_DIAGRAM_SHOTS){fs.mkdirSync(process.env.PV_DIAGRAM_SHOTS,{recursive:true});await m.screenshot({path:path.join(process.env.PV_DIAGRAM_SHOTS,path.basename(f)+".png")});}
       await p.keyboard.press("Escape");await m.waitFor({state:"detached"});
    }
    await p.click('[data-view="check"]');await p.click("#runBtn");
    await p.waitForFunction(()=>!S.run.running&&works().length===5&&works().every(w=>w.outcome.status==="done"),{},{timeout:65000});
    const sent=calls.filter(c=>c.model==="diagram-test").map(c=>c.messages.filter(m=>m.role==="user").map(m=>m.content).join("\n"));
    assert.equal(sent.length,5);for(const [fmt,n] of [["Visio",1],["SVG",1],["OpenDocument Draw",1],["XMind",2]])assert.equal(sent.filter(s=>s.includes("Схема "+fmt)&&s.includes("Записать")&&s.includes("Принять заявку снова")).length,n,fmt);
    assert.deepEqual(errors,[]);console.log("Diagrams OK: SVG, VSDX (two pages), ODG, XMind JSON/XML: import, modal, structure, read-only and five actual grading requests");
  } finally {await browser?.close();await servers.close();if(fake.listening)await new Promise(r=>fake.close(r));fs.rmSync(temp,{recursive:true,force:true});}
})().catch(err=>{console.error(err);process.exitCode=1;});
