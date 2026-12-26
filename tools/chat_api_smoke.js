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
  await api("set_settings",{settings:{onboarded:true,chat_layout:"window",updates:{mode:"manual"},providers:[provider],active_provider:provider.id,sound:false}});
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
  // The only network target in these tests is our loopback fixture. openai kind
  // on the same origin exercises the actual off-device policy without external data.
  const plain=await api("chat_history_new",{mode:"global",refs:[]});
  const prepare=(tid,text,extra={})=>api("chat_prepare_send",{thread_id:tid,body:text,refs:[],attachments:[],forget_refs:true,...extra});
  const submit=async(plan,opts)=>awaitRun(api,(await api("chat_send",{plan_id:plan.plan_id,...opts})).run_id);
  const target=async(p)=>api("set_settings",{settings:{providers:[p],active_provider:p.id}});
  let trial=await prepare(plain.id,"Свободный вопрос");
  assert.equal(trial.review_required,true);assert.equal(trial.plain_local,true);
  await assert.rejects(api("chat_send",{plan_id:trial.plan_id,confirm:false,remember_scope:true}));
  assert.equal((await submit(trial,{confirm:true,remember_scope:true})).status,"done");
  trial=await prepare(plain.id,"Ещё вопрос");assert.equal(trial.review_required,false);
  assert.equal((await submit(trial,{confirm:false})).status,"done");
  await stop();
  ({api,base,stop}=await servers.server(profile));
  assert.equal((await prepare(plain.id,"После перезапуска")).review_required,false);
  const second=await api("chat_history_new",{mode:"global",refs:[]});
  assert.equal((await prepare(second.id,"Тот же локальный маршрут")).review_required,false);
  const changed=await prepare(t.id,"Выбран файл",{attachments:[aid]});assert.equal(changed.review_required,true);
  await assert.rejects(submit(changed,{confirm:false}));
  assert.equal((await prepare(t.id,"Выбрана работа",{refs:[work]})).review_required,true);
  await target({...provider,model:"other-model"});
  assert.equal((await prepare(plain.id,"Другая модель")).review_required,true);
  await target({...provider,base_url:provider.base_url+"/other"});
  assert.equal((await prepare(plain.id,"Другой путь")).review_required,true);
  const off={...provider,id:"off-device-consent-fixture",kind:"openai"};
  await target(off);
  trial=await prepare(plain.id,"Внешний вопрос");assert.equal(trial.off_device,true);assert.equal(trial.review_required,true);
  await assert.rejects(submit(trial,{confirm:false}));
  assert.equal((await submit(trial,{confirm:true,remember_scope:true})).status,"done");
  trial=await prepare(plain.id,"Внешний вопрос 2");assert.equal(trial.review_required,false);
  assert.equal((await submit(trial,{confirm:false})).status,"done");
  assert.equal((await prepare(second.id,"Другой диалог")).review_required,true);
  assert.equal((await prepare(plain.id,"Новый источник",{refs:[work]})).review_required,true);
  const outstanding=await prepare(plain.id,"Подготовлено до отзыва");assert.equal(outstanding.review_required,false);
  await api("chat_send_trust_reset");
  await assert.rejects(submit(outstanding,{confirm:false}));
  await target(provider);
  assert.equal((await prepare(second.id,"После сброса")).review_required,true);
  trial=await prepare(second.id,"Сохраняем ещё раз");
  assert.equal((await submit(trial,{confirm:true,remember_scope:true})).status,"done");
  const exported=path.join(temp,"history.json");
  await api("chat_export",{thread_id:second.id,format:"json",path:exported,confirmed:true});
  assert.doesNotMatch(fs.readFileSync(exported,"utf8"),/"send_scope"|"remember_scope"|"foreign_history"/);
  const imp=await api("chat_import_preview",{path:exported});
  await api("chat_import_apply",{path:exported,preview_token:imp.preview_token,mode:"merge",confirmed:true});
  assert.equal((await prepare(second.id,"После переноса")).review_required,true);

  calls.length=0;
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
  const reviewTrust=await prepare(t.id,"Продолжаем разбор",{refs:[work]});
  assert.equal(reviewTrust.review_required,true);
  assert.equal((await submit(reviewTrust,{confirm:true,remember_scope:true})).status,"done");
  answer="Предложение.\n```proverka-action\n"+JSON.stringify({kind:"set_tag",targets:["W1"],tag:"retake",on:true})+"\n```";
  const proposalPlan=await api("chat_prepare_send",{thread_id:t.id,body:"Предложи метку пересдачи для выбранной работы",refs:[work],attachments:[]});
  assert.equal(proposalPlan.review_required,false);
  const proposed=await awaitRun(api,(await api("chat_send",{plan_id:proposalPlan.plan_id,confirm:false})).run_id);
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
    await chat.locator("#rememberSendScope").check();
    await chat.locator("#modalOk").click();
    await chat.locator("#modal").waitFor({state:"hidden"});
    await chat.locator("#messages").getByText("Тест отдельного окна",{exact:true}).waitFor({timeout:12000}).catch(async error=>{console.error("UI snapshot",await chat.locator("#status").textContent(),await chat.locator("#messages").textContent(),await chat.locator("#composer").inputValue(),errors);throw error;});
    await chat.locator("#stop").waitFor({state:"visible",timeout:10000});
    await chat.locator("#dockChat").click();
    assert.match(await chat.locator("#status").innerText(),/Дождитесь ответа/);
    assert.equal(await page.locator("#chatDockPreview").count(),0);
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
    await chat.locator("#composer").press("Control+Enter");
    await chat.locator("#messages").getByText("Следующий вопрос, набранный во время ответа",{exact:true}).waitFor();
    await chat.locator("#status").filter({hasText:"Ответ готов"}).waitFor();
    assert.equal(await chat.locator("#modal").isVisible(),false);
    assert.equal(calls.length,priorCalls+2);
    assert.deepEqual(errors,[]);
    if(process.env.PV_CHAT_SHOTS){
      fs.mkdirSync(process.env.PV_CHAT_SHOTS,{recursive:true});
      await chat.screenshot({path:path.join(process.env.PV_CHAT_SHOTS,"assistant-chat-conversation.png")});
    }
    await chat.locator("#historyToggle").click();
    await chat.locator("#history").waitFor();
    await chat.locator("#resetSendReview").click();
    await chat.locator("#resetSendStatus").filter({hasText:"Проверка включена"}).waitFor();
    await chat.locator("#historyClose").click();
    await chat.locator("#composer").fill("После отзыва покажи состав");
    await chat.locator("#composer").press("Control+Enter");
    await chat.locator("#modal[open] #rememberSendScope").waitFor();
    assert.equal(await chat.locator("#rememberSendScope").isChecked(),false);
    await chat.locator("#modalCancel").click();
    assert.equal(calls.length,priorCalls+2);
    await chat.locator("#historyToggle").click();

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
