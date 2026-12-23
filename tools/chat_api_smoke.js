"use strict";
// Real engine + local synthetic provider. Never send real student materials or use an external service.
const assert=require("node:assert/strict"),fs=require("node:fs"),os=require("node:os"),path=require("node:path"),http=require("node:http");
const {once}=require("node:events"),{setTimeout:delay}=require("node:timers/promises");
const servers=require("./audit_smoke_server")();
(async()=>{
 const temp=fs.mkdtempSync(path.join(os.tmpdir(),"pv-chat-"));
 let calls=[],hold=false,uiSlow=false,pending=new Set(),answer="Учебный ответ: контекст получен.";
 const mock=http.createServer(async(req,res)=>{
   if(req.method!=="POST"){res.setHeader("Content-Type","application/json");return res.end(JSON.stringify({data:[{id:"chat-qa"}]}))}
   let raw="";for await(const chunk of req)raw+=chunk;
   const body=JSON.parse(raw);calls.push({path:req.url,body});
   if(hold){pending.add(res);res.on("close",()=>pending.delete(res));return}
   if(uiSlow)await delay(2000);
   const content=answer;
   if(body.stream){
     res.setHeader("Content-Type","text/event-stream");
     res.write("data: "+JSON.stringify({choices:[{delta:{role:"assistant",content:content.slice(0,Math.ceil(content.length/2))}}]})+"\n\n");
     await delay(80);
     res.write("data: "+JSON.stringify({choices:[{delta:{content:content.slice(Math.ceil(content.length/2))},finish_reason:"stop"}],usage:{prompt_tokens:39,completion_tokens:10,total_tokens:49}})+"\n\n");
     return res.end("data: [DONE]\n\n");
   }
   res.setHeader("Content-Type","application/json");
   res.end(JSON.stringify({choices:[{message:{role:"assistant",content},finish_reason:"stop"}],usage:{prompt_tokens:39,completion_tokens:10,total_tokens:49}}));
 });
 const profile=path.join(temp,"profile");
 async function awaitRun(api,run_id,timeout=10000){const limit=Date.now()+timeout;while(Date.now()<limit){const r=await api("chat_run_get",{run_id});if(r.status!=="running"&&r.status!=="pending")return r;await delay(60)}throw Error("chat run timeout")}
 try{
  mock.listen(0,"127.0.0.1");await once(mock,"listening");
  let {api,base,stop}=await servers.server(profile);
  const provider={id:"local-chat",kind:"llamacpp",name:"Тестовый локальный",model:"chat-qa",base_url:"http://127.0.0.1:"+mock.address().port+"/v1",retries:0,timeout:10};
  await api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},providers:[provider],active_provider:provider.id,sound:false}});
  const t=await api("chat_history_new",{mode:"global",refs:[]});
  assert.ok(t.id,"thread ID missing");
  const workPath=path.join(temp,"Учебный Пример.txt");
  const attachPath=path.join(temp,"Справка.txt");
  fs.writeFileSync(workPath,"Доказательство: учебный маркер 927.");
  fs.writeFileSync(attachPath,"Дополнительный материал: файл маркер 532.");
  const added=await api("add_paths",{kind:"works",paths:[workPath],group:"Учебная фиктивная",free_check:true});
  assert.ok(added.added_ids?.length===1,"work import failed");
  const refs=await api("chat_entities_search",{query:"Учебный"});
  const work=refs.items.find(e=>e.kind==="work"&&e.id===added.added_ids[0]);
  assert.ok(work,"@ work not found");
  const attached=await api("chat_attach",{thread_id:t.id,paths:[attachPath]});
  const aid=attached.attachments?.find(a=>a.name==="Справка.txt")?.id;
  assert.ok(aid,"file attachment missing");
  const body="Проверь этот учебный пример";
  const send=await api("chat_prepare_send",{thread_id:t.id,body,refs:[work],attachments:[aid]});
  assert.match(send.preview,/маркер 927/u);assert.match(send.preview,/маркер 532/u);
  assert.ok(!send.preview.includes(attachPath),"full path leaked");
  assert.ok(send.plan_id);assert.equal(calls.length,0,"preview contacted provider");
  const r=await api("chat_send",{plan_id:send.plan_id,confirm:true});
  assert.ok(r.run_id);const done=await awaitRun(api,r.run_id);
  assert.equal(done.status,"done",JSON.stringify(done));assert.match(done.body,/контекст получен/u);
  assert.ok(calls.some(c=>JSON.stringify(c.body).includes("маркер 927")&&JSON.stringify(c.body).includes("маркер 532")),"selected context not sent");
  assert.equal(fs.readFileSync(attachPath,"utf8"),"Дополнительный материал: файл маркер 532.");
  await api("set_settings",{settings:{providers:[{...provider,id:"external",kind:"openai",base_url:"https://example.invalid/v1"},provider],active_provider:"external"}});
  const external=await api("chat_prepare_send",{thread_id:t.id,body:"Пример",refs:[work],attachments:[]});
  assert.equal(external.confirm,true,"external consent missing");
  await assert.rejects(api("chat_send",{plan_id:external.plan_id,confirm:false}),"external send without confirmation accepted");
  await api("set_settings",{settings:{providers:[provider],active_provider:provider.id}});
  const saved=await api("chat_history_get",{id:t.id});
  assert.ok(JSON.stringify(saved).includes("контекст получен"),"response missing from history");
  await assert.rejects(api("chat_send",{plan_id:send.plan_id,confirm:true}),"replayed send plan accepted");
  answer="Предложение.\n```proverka-action\n"+JSON.stringify({kind:"set_tag",targets:["W1"],tag:"retake",on:true})+"\n```";
  const proposalPlan=await api("chat_prepare_send",{thread_id:t.id,body:"Предложи метку пересдачи для выбранной работы",refs:[work],attachments:[]});
  const proposed=await awaitRun(api,(await api("chat_send",{plan_id:proposalPlan.plan_id,confirm:true})).run_id);
  assert.equal(proposed.status,"done",JSON.stringify(proposed));
  assert.equal(proposed.proposals.length,1,JSON.stringify(proposed));
  const pendingAction=proposed.proposals[0];
  const before=await api("work",{id:work.id});
  assert.ok(!before.review_tags.includes("retake"),"model changed tag before teacher confirmation");
  const receipt=await api("chat_action_confirm",{thread_id:t.id,action_id:pendingAction.action_id,revision:pendingAction.revision});
  assert.equal(receipt.status,"applied");
  assert.ok((await api("work",{id:work.id})).review_tags.includes("retake"));
  await assert.rejects(api("chat_action_confirm",{thread_id:t.id,action_id:pendingAction.action_id,revision:pendingAction.revision}),"action replay accepted");
  answer="Учебный ответ: контекст получен.";
  const next=await api("chat_prepare_send",{thread_id:t.id,body:"Запрос для отмены",refs:[],attachments:[]});
  hold=true;const c=await api("chat_send",{plan_id:next.plan_id,confirm:true});
  await delay(200);await api("chat_cancel",{run_id:c.run_id});
  const stopped=await awaitRun(api,c.run_id);assert.match(stopped.status,/^cancelled$|^stopped$/);
  for(const res of pending)res.destroy();pending.clear();hold=false;
  await stop();
  ({api,base}=await servers.server(profile));
  const resumed=await api("chat_history_get",{id:t.id});assert.ok(JSON.stringify(resumed).includes("контекст получен"));
  const {chromium}=require("playwright"), browser=await chromium.launch();
  try{
    const page=await browser.newPage({viewport:{width:1250,height:850},reducedMotion:"reduce"}),errors=[];
    page.on("pageerror",e=>errors.push(String(e)));
    await page.goto(base);
    const [chat]=await Promise.all([page.waitForEvent("popup"),page.locator("#chatGlobalBtn").click()]);
    chat.on("pageerror",e=>errors.push(String(e)));
    await chat.locator("#mode").filter({hasText:"Свободный диалог"}).waitFor({timeout:20000});
    await chat.locator("#composer:not([readonly])").waitFor({timeout:20000});
    await chat.locator("#composer").fill("Тест отдельного окна");
    await chat.locator("#send:not([disabled])").waitFor({state:"visible",timeout:15000});
    const priorCalls=calls.length;
    await chat.locator("#composer").press("Control+Enter");
    await chat.locator("#modal[open] #modalTitle").filter({hasText:"Перед отправкой"}).waitFor({timeout:15000}).catch(async error=>{console.error("UI confirmation snapshot",await chat.locator("#status").textContent(),await chat.locator("#composer").inputValue(),await chat.locator("#mode").textContent(),errors);throw error;});
    assert.equal(calls.length,priorCalls,"model contacted before UI confirmation");
    uiSlow=true;
    await chat.locator("#modalOk").click();
    await chat.locator("#modal").waitFor({state:"hidden"});
    await chat.locator("#messages").getByText("Тест отдельного окна",{exact:true}).waitFor({timeout:12000}).catch(async error=>{console.error("UI snapshot",await chat.locator("#status").textContent(),await chat.locator("#messages").textContent(),await chat.locator("#composer").inputValue(),errors);throw error;});
    await chat.locator("#stop").waitFor({state:"visible",timeout:10000});
    assert.equal(await chat.locator("#composer").evaluate(e=>e.readOnly||e.disabled),false);
    await chat.locator("#composer").fill("Следующий вопрос, набранный во время ответа");
    assert.equal(await chat.locator("#send").isDisabled(),true);
    await chat.locator("#stop").waitFor({state:"hidden",timeout:20000});
    await chat.locator("#status").filter({hasText:"Ответ готов"}).waitFor({timeout:15000});
    assert.ok(calls.length>priorCalls,"UI did not contact provider after confirmation");
    uiSlow=false;
    assert.equal(await chat.locator("#composer").inputValue(),"Следующий вопрос, набранный во время ответа");
    assert.equal(await chat.locator("#send").isEnabled(),true);
    assert.equal(calls.length,priorCalls+1,"draft was submitted automatically");
    assert.deepEqual(errors,[]);
    if(process.env.PV_CHAT_SHOTS){
      fs.mkdirSync(process.env.PV_CHAT_SHOTS,{recursive:true});
      await chat.screenshot({path:path.join(process.env.PV_CHAT_SHOTS,"assistant-chat-conversation.png")});
    }
    await chat.locator("#historyToggle").click();
    await chat.locator("#history").waitFor();
    if(process.env.PV_CHAT_SHOTS){
      fs.mkdirSync(process.env.PV_CHAT_SHOTS,{recursive:true});
      await chat.screenshot({path:path.join(process.env.PV_CHAT_SHOTS,"assistant-chat.png")});
    }
    await chat.close();
    console.log("OK: actual main UI opens chat; keyboard send, local model response, draft preserved during generation, history drawer");
  }finally{await browser.close()}
  console.log("OK: actual chat preview, @work+file, provider response/usage, external consent, one-use grade-safe proposal and send, stop, history after restart");
 }finally{for(const res of pending)res.destroy();await servers.close();await new Promise(r=>mock.close(r));fs.rmSync(temp,{recursive:true,force:true})}
})().catch(err=>{console.error(err);process.exitCode=1});
