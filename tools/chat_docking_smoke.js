"use strict";
// Real application entry, real engine, synthetic profile. No model is configured.
const assert=require("node:assert/strict"),fs=require("node:fs"),os=require("node:os"),path=require("node:path");
const {chromium}=require("playwright"),servers=require("./audit_smoke_server")();
(async()=>{
 const temp=fs.mkdtempSync(path.join(os.tmpdir(),"pv-dock-"));let browser;
 try {
  const {base,api}=await servers.server(path.join(temp,"profile"));
  await api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},sound:false}});
  browser=await chromium.launch();
  const ctx=await browser.newContext({viewport:{width:1250,height:850},reducedMotion:"reduce"});
  const bad=[],errors=[],sent=[];
  ctx.on("request",r=>{if(/^https?:/.test(r.url())&&new URL(r.url()).origin!==base)bad.push(r.url());if(r.url().endsWith("/chat_send"))sent.push(r.url());});
  ctx.on("page",p=>p.on("pageerror",e=>errors.push(String(e))));
  const main=await ctx.newPage();await main.goto(base);
  const dock=()=>main.frameLocator("#chatDockPreview");
  const frame=()=>main.frames().find(f=>f.url().endsWith("/chat.html"));
  await main.locator("#chatGlobalBtn").click();await dock().locator("#composer:not([readonly])").waitFor();
  assert.equal(ctx.pages().length,1);
  const text="Как объяснить группе разницу между формулой и числом в ячейке Excel? Предложи два вопроса для устной защиты.";await dock().locator("#composer").fill(text);
  if(process.env.PV_CHAT_SHOTS){fs.mkdirSync(process.env.PV_CHAT_SHOTS,{recursive:true});await main.screenshot({path:path.join(process.env.PV_CHAT_SHOTS,"chat-docked.png")});}
  const tid=await frame().evaluate(()=>thread.id);
  await dock().locator("#backToApp").click();await main.locator("#chatDockPreview").waitFor({state:"hidden"});
  await main.locator("#chatGlobalBtn").click();assert.equal(await dock().locator("#composer").inputValue(),text);
  const [popup]=await Promise.all([main.waitForEvent("popup"),dock().locator("#dockChat").click()]);
  await popup.locator("#composer:not([readonly])").waitFor();
  if(process.env.PV_CHAT_SHOTS)await popup.screenshot({path:path.join(process.env.PV_CHAT_SHOTS,"chat-window.png")});
  assert.equal(await main.locator("#chatDockPreview").count(),0);
  assert.equal(await popup.locator("#composer").inputValue(),text);assert.equal(await popup.evaluate(()=>thread.id),tid);
  await main.locator("#chatGlobalBtn").click();assert.equal(ctx.pages().length,2);
  assert.equal((await api("state")).settings.chat_layout,"window");
  await popup.locator("#composer").fill(text+" 2");await popup.locator("#dockChat").click();
  await dock().locator("#composer:not([readonly])").waitFor();
  assert.equal(await dock().locator("#composer").inputValue(),text+" 2");assert.equal(await frame().evaluate(()=>thread.id),tid);
  assert.equal(ctx.pages().length,1);assert.equal((await api("state")).settings.chat_layout,"docked");
  for(const width of [420,1280,720]){
   await main.setViewportSize({width,height:540});const bounds=await main.locator("#chatDockPreview").boundingBox();assert.deepEqual(bounds,{x:0,y:0,width,height:540});
   for(const id of ["backToApp","dockChat","composer"]){const b=await dock().locator("#"+id).boundingBox();assert.ok(b&&b.x>=0&&b.x+b.width<=width+1&&b.y>=0&&b.y+b.height<=541,id+" outside dock at "+width);}
  }
  await dock().locator("#backToApp").click();await main.locator("#chatGlobalBtn:focus").waitFor();
  await main.locator("#setBtn").click();await main.locator("#sChatLayout").selectOption("window");
  await main.waitForFunction(()=>S.state.settings.chat_layout==="window");
  await main.reload();
  const [next]=await Promise.all([main.waitForEvent("popup"),main.locator("#chatGlobalBtn").click()]);
  await next.locator("#composer:not([readonly])").waitFor();assert.equal(await next.evaluate(()=>thread.id),tid);
  assert.equal((await api("chat_history_list")).threads.length,1);
  assert.deepEqual(sent,[]);assert.deepEqual(bad,[]);assert.deepEqual(errors,[]);
  console.log("OK: default docking / back / detach / reuse / attach / resize / settings + restart / same thread, draft and no implicit send");
 }finally{if(browser)await browser.close();await servers.close();fs.rmSync(temp,{recursive:true,force:true});}
})().catch(e=>{console.error(e);process.exitCode=1;});
