"use strict";
// Actual dialog interactions in Chromium. A silent WebAudio adapter records the
// synthesized notes/gains; no real audio device, student data, model or network.
const assert=require("node:assert/strict"),http=require("node:http"),fs=require("node:fs/promises"),path=require("node:path"),{chromium}=require("playwright"),{setTimeout:delay}=require("node:timers/promises");
const until=async(page,fn,arg)=>{for(let n=0;n<100;n++){if(await page.evaluate(fn,arg))return;await delay(60);}throw Error("UI state did not settle: "+fn);};
(async()=>{
 const root=path.resolve(__dirname,"../ui"),server=http.createServer(async(req,res)=>{
  try{
   const file=path.resolve(root,"."+new URL(req.url,"http://localhost").pathname);if(!file.startsWith(root+path.sep))throw Error();
   res.setHeader("content-type",({".html":"text/html; charset=utf-8",".js":"text/javascript",".css":"text/css"})[path.extname(file)]||"application/octet-stream");res.end(await fs.readFile(file));
  }catch(_){res.writeHead(404).end();}
 });let browser;
 try {
  await new Promise(r=>server.listen(0,"127.0.0.1",r));
  browser=await chromium.launch();
  const page=await browser.newPage(),errors=[];page.on("pageerror",e=>errors.push(String(e)));
  await page.route("**/*",route=>new URL(route.request().url()).hostname==="127.0.0.1"?route.continue():route.abort());
  await page.addInitScript(()=>{
   const audit=window.audit={events:[],notes:[],gains:[],files:[],status:"running",reads:0,id:0,run:null,prefs:{sound:true,sound_volume:.5,sound_scheme:"synth",sound_pack:"piano"}};
   const param=()=>({value:0,setValueAtTime(){},linearRampToValueAtTime(v){audit.gains.push(v);},exponentialRampToValueAtTime(v){audit.gains.push(v);}});
   const connect=function(target){return target;};
   window.AudioContext=class {
    constructor(){this.currentTime=1;this.destination={};this.state="running";this.sampleRate=24000;}
    resume(){this.state="running";return Promise.resolve();}
    createOscillator(){return{type:"sine",frequency:param(),connect,start(){audit.notes.push(this.type);},stop(){}};}
    createGain(){return{gain:param(),connect};}
    createBiquadFilter(){return{frequency:param(),Q:param(),connect};}
    createBufferSource(){return{connect,start(){audit.notes.push("file");},stop(){}};}
    createBuffer(_c,n){return{getChannelData(){return new Float32Array(n);}};}
    async decodeAudioData(){return{duration:.3,numberOfChannels:1};}
   };
   const thread={id:"chat-thread",mode:"global",messages:[],refs:[],attachments:[]};
   window.__TAURI__={event:{listen:()=>Promise.resolve()},core:{invoke:async(cmd,p)=>{
    if(cmd!=="chat_bridge")throw Error("Unexpected "+cmd);const payload=JSON.parse(p.payload||"{}");let out={};
    switch(p.method){
     case "chat_prefs_get":out={retention_days:90};break;
     case "chat_history_list":out={threads:[thread]};break;
     case "chat_history_get":case "chat_history_new":out=thread;break;
     case "shell":out={contexts:[],mic_state:1,sound:audit.prefs};break;
     case "chat_sound_settings":out=audit.prefs;break;
     case "chat_stt_get":out={mode:"windows"};break;
     case "chat_prepare_send":out={plan_id:"p",provider:"QA",notes:[],preview:payload.body};break;
     case "chat_plan_cancel":break;
     case "chat_send":
       if(audit.rejectSend)throw Error("Не удалось отправить");
       audit.id++;audit.reads=0;audit.run=String(audit.id);out={run_id:audit.run};break;
     case "chat_run_get":
       audit.reads++;if(audit.status==="running")out={status:"running",body:"Порция "+audit.reads};
       else {out={status:audit.status,error:"Тест ошибки"};audit.run=null;}
       break;
     case "chat_cancel":audit.status="cancelled";break;
     case "sound_read":audit.files.push(payload);out={data:"UklGRg=="};break;
     default:throw Error("Unexpected bridge "+p.method);
    }return JSON.stringify(out);
   }}};
  });
  await page.goto("http://127.0.0.1:"+server.address().port+"/chat.html");
  await until(page,()=>!!thread);
  await page.evaluate(()=>{const original=SND.play.bind(SND);SND.play=(n,a)=>{audit.events.push(n);return original(n,a);};});
  const snapshot=()=>page.evaluate(()=>({events:audit.events.slice(),notes:audit.notes.slice(),gains:audit.gains.slice(),files:audit.files.slice()}));
  async function begin(prefs,rejectSend=false){
   await page.evaluate(({prefs,rejectSend})=>{audit.prefs=prefs;audit.status="running";audit.events.length=audit.notes.length=audit.gains.length=audit.files.length=0;audit.rejectSend=rejectSend;SND.last={};},{prefs,rejectSend});
   await page.locator("#composer").fill("Тест звука");
   await page.locator("#send").click();await page.locator("#modalOk").click();
   await until(page,()=>audit.events.length>=1);
   if(!rejectSend)await until(page,()=>audit.reads>=2);
  }
  async function finish(status){
   if(status==="cancelled")await page.locator("#stop").click();
   else await page.evaluate(s=>audit.status=s,status);
   await until(page,()=>!run);await delay(400);return snapshot();
  }
  let prefs={sound:true,sound_volume:.5,sound_scheme:"synth",sound_pack:"piano"};
  await begin(prefs);let partial=await snapshot();assert.deepEqual(partial.events,["pop"]);
  let full=await finish("done");assert.deepEqual(full.events,["pop","batch"]);assert.ok(full.notes.includes("sawtooth"));assert.ok(full.notes.length>partial.notes.length);const peak=Math.max(...full.gains);
  // Same real algorithms at half volume; values are inspected before reaching an audio device.
  await begin({...prefs,sound_volume:.25});let half=await finish("done");assert.ok(Math.abs(Math.max(...half.gains)*2-peak)<1e-8);
  for(const mute of [{sound:false},{sound_volume:0},{sound_scheme:"silent"},{sound_events:{ui:false,finish:false,errors:false}}]){
   await begin({...prefs,...mute});let quiet=await finish("done");assert.deepEqual(quiet.notes,[]);assert.deepEqual(quiet.events,["pop","batch"]);
  }
  // Existing custom imported completion file must be used instead of the synthesized chord.
  await begin({...prefs,sound_bindings:{batch:"file:wav"}});let file=await finish("done");assert.deepEqual(file.files,[{event:"batch",ext:"wav"}]);assert.ok(file.notes.includes("file"));
  // Turning sound off while a response is still streaming must suppress its completion sound.
  await begin(prefs);partial=await snapshot();await page.evaluate(()=>audit.prefs.sound=false);full=await finish("done");assert.deepEqual(full.notes,partial.notes);
  await begin(prefs);partial=await snapshot();full=await finish("cancelled");assert.deepEqual(full.events,["pop"]);assert.deepEqual(full.notes,partial.notes);
  await begin(prefs);const failed=await finish("error");assert.deepEqual(failed.events,["pop","error"]);assert.ok(failed.notes.includes("sawtooth"));
  await begin(prefs,true);await delay(300);assert.deepEqual((await snapshot()).events,["error"]);
  assert.deepEqual(errors,[]);
  console.log("OK: actual chat send & poll UI, one sound per send/final/error; no token or cancel sounds, shared pack/scheme/volume/mute/event toggles, custom file, live muting.");
 }finally{if(browser)await browser.close();if(server.listening)await new Promise(r=>server.close(r));}
})().catch(err=>{console.error(err);process.exitCode=1;});
