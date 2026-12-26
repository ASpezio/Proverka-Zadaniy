"use strict";
// Real Chromium + disposable engine + loopback-only model. Covers generated reply,
// persisted evidence, imported/untrusted metadata, theme and responsive layout.
const assert=require("node:assert/strict"), fs=require("node:fs"), os=require("node:os"), path=require("node:path"),http=require("node:http");
const {once}=require("node:events"), {setTimeout:delay}=require("node:timers/promises"),{chromium}=require("playwright");
const servers=require("./audit_smoke_server")(), tmp=fs.mkdtempSync(path.join(os.tmpdir(),"pv-md-"));
const quote="Автоматическая оценка: 4; ручная: null; разрешённая к записи в журнал: null.";
const answer=[
  "## Коротко","","Я не могу подтвердить, **почему** именно 4.","","Что подтверждено источником:",
  "- [[S1|"+quote+"]]","  - *Ручной оценки нет*.","- [[S1|Подставленная фраза]]","- [[S2|"+quote+"]]","Мой подсчёт по [[S2]].","","[[]]",
  "","### Что видно в самой работе","","> Проверяйте источники.\n> Вывод отдельно.","","---","",
  "1. Открыть журнал","2. Сравнить `amount_total`","",
  "| Поле | Результат |","| --- | --- |","| Оценка | 4 |","| Источник | [[S1|"+quote+"]] |","",
  "```js","const n = 4; // **как написано**","```","",
  "Пример буквальной HTML-разметки: <b>текст</b> и <script type='text/plain'>учебный текст</script>.","![Внешнее вложение](https://media.invalid/image.png)",
  "[Ссылка](https://media.invalid/doc)","","## Широкая таблица","","| "+Array.from({length:16},(_,i)=>"Колонка "+i).join(" | ")+" |",
  "| "+Array(16).fill("---").join(" | ")+" |","| "+Array(16).fill("ОченьДлиннаяСтрокаПоля").join(" | ")+" |"
].join("\n");
async function until(page,predicate,arg){for(let i=0;i<100;i++){if(await page.evaluate(predicate,arg))return;await delay(60);}throw Error("UI state did not settle");}
const model=http.createServer(async(req,res)=>{
  let raw="";for await(const chunk of req)raw+=chunk;
  if(req.method!=="POST"){res.setHeader("Content-Type","application/json");return res.end(JSON.stringify({data:[{id:"fixture"}]}));}
  assert.ok(JSON.parse(raw).messages.some(m=>JSON.stringify(m).includes(quote)));
  if(!JSON.parse(raw).stream){res.setHeader("Content-Type","application/json");return res.end(JSON.stringify({choices:[{message:{role:"assistant",content:answer},finish_reason:"stop"}],usage:{prompt_tokens:123,completion_tokens:111}}));}
  const choice={choices:[{delta:{role:"assistant",content:answer},finish_reason:"stop"}]};
  res.setHeader("content-type","text/event-stream");res.end("data: "+JSON.stringify(choice)+"\n\ndata: [DONE]\n\n");
});
(async()=>{
  let browser;try{
    model.listen(0,"127.0.0.1");await once(model,"listening");
    const {api,base}=await servers.server(path.join(tmp,"profile"));
    const provider={id:"md",kind:"llamacpp",name:"Тестовый",model:"fixture",base_url:"http://127.0.0.1:"+model.address().port+"/v1",retries:0,timeout:10};
    await api("set_settings",{settings:{onboarded:true,chat_layout:"window",providers:[provider],active_provider:"md",updates:{mode:"manual"}}});
    const t=await api("chat_history_new",{mode:"global"}),file=path.join(tmp,"Учебный пример.txt");fs.writeFileSync(file,quote);
    const a=await api("chat_attach",{thread_id:t.id,paths:[file]});
    const plan=await api("chat_prepare_send",{thread_id:t.id,body:"Почему 4?",refs:[],attachments:[a.attachments[0].id]});
    const {run_id}=await api("chat_send",{plan_id:plan.plan_id,confirm:true});
    let done;for(let i=0;i<150;i++){done=await api("chat_run_get",{run_id});if(done.status==="done")break;await delay(80);}
    assert.equal(done.status,"done",JSON.stringify(done));assert.ok(done.citations.some(c=>c.source==="S1"&&c.match==="exact"),JSON.stringify(done.citations));
    browser=await chromium.launch();
    const ctx=await browser.newContext({viewport:{width:1250,height:850},reducedMotion:"reduce"}),main=await ctx.newPage(), requests=[],errors=[];
    ctx.on("request",r=>{if(r.url().includes("media.invalid"))requests.push(r.url());});
    await main.goto(base);const [chat]=await Promise.all([main.waitForEvent("popup"),main.locator("#chatGlobalBtn").click()]);
    chat.on("pageerror",e=>errors.push(String(e)));
    await chat.locator("#composer").waitFor();await until(chat,()=>typeof thread!=="undefined"&&!!thread);
    await chat.evaluate(async id=>{await selectThread(id);},t.id);
    const msg=chat.locator(".message.assistant"),md=msg.locator(".chat-md");await md.locator("h3").first().waitFor();
    assert.equal(await md.locator("h3").first().textContent(),"Коротко");
    assert.equal(await md.locator("strong").first().textContent(),"почему");
    assert.equal(await md.locator("ul ul em").textContent(),"Ручной оценки нет");assert.equal(await md.locator("hr").count(),1);
    assert.equal(await md.locator("ol > li").count(),2);assert.equal(await md.locator("blockquote br").count(),1);
    assert.match(await md.locator("pre code").textContent(),/\*\*как написано\*\*/);assert.equal(await md.locator("table").count(),2);
    assert.equal(await md.locator("td code").count(),0);assert.equal(await md.locator("ol code").textContent(),"amount_total");
    assert.equal(await md.locator("img, a, b, iframe, script").count(),0);assert.match(await md.textContent(),/<b>текст<\/b>/);
    assert.doesNotMatch(await md.innerText(),/\[\[|\]\]|## Коротко/);
    const linked=md.getByRole("button",{name:"Показать источник S1: Точное совпадение"});assert.equal(await linked.count(),2,JSON.stringify(await chat.evaluate(()=>({c:thread.messages.at(-1).citations,s:thread.messages.at(-1).external_safe,b:[...document.querySelectorAll(".chat-cite-badge")].map(x=>x.textContent)}))));
    assert.equal(await md.locator(".chat-cite-badge:not(button)").count(),3);assert.equal(await md.getByText("S2 · ссылка модели",{exact:true}).count(),1);
    await linked.first().click();
    assert.equal(await msg.locator("details").getAttribute("open"),"");assert.ok(await chat.evaluate(()=>document.activeElement?.textContent.includes("Учебный пример")));
    await msg.locator("summary").click();
    // Import drops runner-only trust flags. Even apparently exact archived rows
    // and a different source using the same words must never become verified.
    const untrusted=await chat.evaluate(({answer,quote})=>{
      const c={source:"S1",quote,match:"exact",hallucinated:false,locations:[{start:0,end:10}]};
      return [
        ChatMarkdown.render({body:answer,citations:[c],status:"done"}).body.querySelectorAll("button").length,
        ChatMarkdown.render({body:"[[S2|"+quote+"]]",citations:[c],status:"done",external_safe:false}).body.querySelectorAll("button").length,
        ChatMarkdown.render({body:"[[S1|"+quote+"]]",citations:[{...c,match:"similar"}],status:"done",external_safe:false}).body.querySelectorAll("button").length
      ];
    },{answer,quote});assert.deepEqual(untrusted,[0,0,0]);
    for(const theme of ["paper","midnight"]){
      await main.evaluate(th=>applyTheme(th,"notebook"),theme);
      await until(chat,d=>document.documentElement.hasAttribute("data-dark")===d,theme==="midnight");
      for(const width of [420,900,1920,2048]){
        await chat.setViewportSize({width,height:800});
        const dims=await chat.evaluate(()=>{const q=s=>document.querySelector(s),w=s=>q(s).getBoundingClientRect().width;
          const table=q(".chat-table-scroll:last-of-type");return{body:w(".chat-md"),edit:w("#composer"),user:w(".message.user"),total:document.documentElement.scrollWidth,
          viewport:innerWidth,scroll:q("#messages").scrollWidth,client:q("#messages").clientWidth,table:table.scrollWidth,box:table.clientWidth};});
        assert.ok(dims.body>=width*.86&&dims.edit>=width*.86,JSON.stringify(dims));assert.ok(dims.total<=width&&dims.scroll<=dims.client+1,JSON.stringify(dims));
        assert.ok(dims.user<width*.7);if(width===420)assert.ok(dims.table>dims.box);
        if(width>=1920){await chat.locator("#historyToggle").click();
          assert.ok(await chat.evaluate(()=>document.querySelector("#workspace").getBoundingClientRect().left>=document.querySelector("#history").getBoundingClientRect().right-1));
          await chat.locator("#historyClose").click();}
        if(process.env.PV_SCREENSHOTS){fs.mkdirSync(process.env.PV_SCREENSHOTS,{recursive:true});await chat.evaluate(()=>document.getElementById("messages").scrollTo(0,0));await chat.screenshot({path:path.join(process.env.PV_SCREENSHOTS,theme+"-"+width+".png")});}
      }
    }
    assert.deepEqual(errors,[]);assert.deepEqual(requests,[]);console.log("OK: actual persisted model answer, semantic Markdown, exact vs unconfirmed evidence, imported trust boundary, inert HTML/links/images, wide tables, compact user bubble, history, 420/900/1920/2048 px in light & dark.");
  }finally{if(browser)await browser.close();await servers.close();if(model.listening)await new Promise(r=>model.close(r));fs.rmSync(tmp,{recursive:true,force:true});}
})().catch(err=>{console.error(err);process.exitCode=1;});
