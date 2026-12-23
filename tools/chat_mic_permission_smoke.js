"use strict";
// Browser UI only, mocked native settings and virtual input. No hardware/network/STT.
const {chromium}=require("playwright"),assert=require("node:assert/strict"),http=require("node:http"),fs=require("node:fs/promises"),path=require("node:path");
(async()=>{
 const root=path.resolve(__dirname,"../ui"),server=http.createServer(async(req,res)=>{
  try{const p=path.resolve(root,"."+new URL(req.url,"http://localhost").pathname);if(!p.startsWith(root+path.sep))throw Error();
   res.setHeader("content-type",({".js":"application/javascript",".css":"text/css",".html":"text/html; charset=utf-8"})[path.extname(p)]||"application/octet-stream");res.end(await fs.readFile(p));
  }catch{res.writeHead(404).end();}
 });await new Promise(r=>server.listen(0,"127.0.0.1",r));
 let browser;try{
  browser=await chromium.launch();const page=await browser.newPage();page.setDefaultTimeout(7500);
  await page.route("**/*",route=>new URL(route.request().url()).hostname==="127.0.0.1"?route.continue():route.abort());
  await page.addInitScript(()=>{
   const thread={id:"t",mode:"global",messages:[],refs:[],attachments:[]},settings={mode:"api",url:"http://127.0.0.1:8000/v1/audio/transcriptions",model:"fixture"};
   const a=window.audit={arms:0,opened:0,stopped:0,acks:0,controls:[],deny:false,remember:false};
   let persist=JSON.parse(sessionStorage.getItem("mockConsent")||"false");a.remember=persist;
   navigator.mediaDevices.enumerateDevices=async()=>[{kind:"audioinput",deviceId:"synth",label:"Тестовый вход"}];
   navigator.mediaDevices.getUserMedia=async()=>{if(a.deny)throw new DOMException("denied","NotAllowedError");a.opened++;let stopped=false;const track={label:"Синтетический вход",getSettings:()=>({deviceId:"synth"}),stop(){if(!stopped){a.stopped++;stopped=true;}}};return {getAudioTracks:()=>[track],getTracks:()=>[track]};};
   window.__TAURI__={event:{listen:()=>Promise.resolve()},core:{invoke:async(cmd,p)=>{
    if(cmd!=="chat_bridge")throw Error("unexpected "+cmd);const body=JSON.parse(p.payload||"{}");let out={};
    switch(p.method){case "shell":out={mic_state:1,theme:{},contexts:[]};break;case "chat_history_list":out={threads:[thread]};break;case "chat_history_new":case "chat_history_get":out=thread;break;case "chat_prefs_get":out={};break;
     case "chat_stt_get":case "chat_stt_set":out=settings;break;
     case "mic_permission_get":out={remember:persist,granted:false};break;
     case "mic_permission_set":persist=body.remember;a.remember=persist;sessionStorage.setItem("mockConsent",JSON.stringify(persist));break;
     case "mic_arm":a.controls.push(body.action);out={ticket:++a.arms};break;
     case "mic_acquired":if(body.ticket!==a.arms)throw Error("wrong ticket");a.acks++;break;
     default:throw Error("unexpected "+p.method);
    }return JSON.stringify(out);
   }}};
  });
  const errors=[];page.on("pageerror",e=>errors.push(String(e)));
  const settings=page.locator("#sttSettings"),check=page.locator("#rememberMicPermission"),save=page.locator("#modalOk"),cancel=page.locator("#modalCancel"),probe=page.getByRole("button",{name:"Показать микрофоны"}); 
  await page.goto("http://127.0.0.1:"+server.address().port+"/chat.html");await page.waitForFunction(()=>!document.querySelector("#mic").disabled);
  await settings.click();assert.equal(await check.isChecked(),false);await check.check();await cancel.click();await settings.click();assert.equal(await check.isChecked(),false);
  await check.check();await save.click();await page.waitForFunction(()=>audit.remember);assert.equal(await page.evaluate(()=>audit.arms),0);
  await page.reload();await page.waitForFunction(()=>!document.querySelector("#mic").disabled);
  await settings.click();assert.equal(await check.isChecked(),true);assert.equal(await page.evaluate(()=>audit.opened),0);
  // A scripted click does not arm a grant, even during a session with a saved preference.
  await probe.evaluate(button=>button.click());assert.equal(await page.evaluate(()=>audit.arms),0);

  await page.evaluate(()=>audit.deny=true);await probe.click();await page.waitForFunction(()=>document.querySelector("#modalBody [role=status]").textContent.includes("Windows"));assert.equal(await page.evaluate(()=>audit.acks),0);
  await page.evaluate(()=>audit.deny=false);await probe.click();await page.waitForFunction(()=>audit.acks===1&&audit.stopped===1);
  assert.deepEqual(await page.evaluate(()=>audit.controls),["device-list","device-list"]);
  await check.uncheck();await save.click();await page.waitForFunction(()=>!audit.remember);await settings.click();assert.equal(await check.isChecked(),false);
  await cancel.click();await page.evaluate(()=>audit.deny=true);
  await page.locator("#mic").evaluate(button=>button.click());assert.equal(await page.evaluate(()=>audit.arms),2);
  await page.keyboard.press("Control+m");await page.waitForFunction(()=>audit.arms===3&&document.querySelector("#status").textContent.includes("Windows"));
  await page.locator("#mic").click();await page.waitForFunction(()=>audit.arms===4&&document.querySelector("#status").textContent.includes("Windows"));
  assert.deepEqual(await page.evaluate(()=>audit.controls.slice(2)),["record-shortcut","record-button"]);
  assert.deepEqual(errors,[]);console.log("OK: ask by default, canceled opt-in, remembered choice after reopening (no background capture), denied probe has no receipt, only successful probe acknowledges, revoke.");
 }finally{if(browser)await browser.close();await new Promise(r=>server.close(r));}
})().catch(e=>{console.error(e);process.exitCode=1;});
