"use strict";
// Existing sound settings in the actual main interface, including the physically
// restricted Journal edition. Synthesis is measured through a silent WebAudio adapter.
const assert=require("node:assert/strict"),fs=require("node:fs"),os=require("node:os"),path=require("node:path"),{chromium}=require("playwright"),{setTimeout:delay}=require("node:timers/promises");
const {prepare}=require("./prepare_edition_ui"),servers=require("./audit_smoke_server")();
async function until(page,fn,arg){for(let n=0;n<100;n++){if(await page.evaluate(fn,arg))return;await delay(60);}throw Error("UI state did not settle");}
(async()=>{
  const tmp=fs.mkdtempSync(path.join(os.tmpdir(),"sound-settings-"));let browser;
  try {
    browser=await chromium.launch();
    for(const edition of ["checking","journal"]){
      const dist=path.join(tmp,"dist-"+edition);prepare(edition,dist);
      const exe=path.join(process.env.CARGO_TARGET_DIR||"tools/devserver/target",edition,process.env.PV_BUILD||"release",process.platform==="win32"?"devserver.exe":"devserver");
      const prior=process.env.PV_UI_DIR;process.env.PV_UI_DIR=dist;
      const {api,base}=await servers.server(path.join(tmp,"data-"+edition),process.env["PV_"+edition.toUpperCase()+"_SERVER"]||exe);
      if(prior===undefined)delete process.env.PV_UI_DIR;else process.env.PV_UI_DIR=prior;
      await api("set_settings",{settings:{onboarded:true,sound:true,sound_scheme:"minimal",sound_volume:.5}});
      const page=await browser.newPage({viewport:{width:1250,height:850}}),errors=[];page.on("pageerror",e=>errors.push(String(e)));
      await page.addInitScript(()=>{
        window.audioNotes=[];const param=()=>({value:0,setValueAtTime(){},linearRampToValueAtTime(){},exponentialRampToValueAtTime(){}});
        const connect=t=>t;window.AudioContext=class{
          constructor(){this.currentTime=1;this.destination={};this.state="running";this.sampleRate=24000;}
          resume(){return Promise.resolve();}
          createOscillator(){return{type:"sine",frequency:param(),connect,start(){audioNotes.push(this.type);},stop(){}};}
          createGain(){return{gain:param(),connect};}
          createBiquadFilter(){return{frequency:param(),Q:param(),connect};}
          createBufferSource(){return{connect,start(){audioNotes.push("noise");},stop(){}};}
          createBuffer(_,n){return{getChannelData(){return new Float32Array(n);}};}
        };
      });
      await page.goto(base);
      await until(page,()=>typeof S!=="undefined"&&!!S.state?.settings);
      await page.evaluate(()=>openSettings());await page.locator("#sTest").waitFor();
      assert.equal(await page.locator("#sndScheme").count(),edition==="checking"?1:0);
      if(edition==="checking"){
        await page.locator("#sndScheme").selectOption("synth");await until(page,()=>settings().sound_scheme==="synth");
      }else assert.equal(await page.evaluate(()=>typeof SoundStudio),"undefined");
      await page.evaluate(()=>audioNotes.length=0);
      await page.locator("#sTest").click();await until(page,()=>audioNotes.length>0);
      assert.ok(await page.evaluate(()=>audioNotes.includes("sawtooth"))=== (edition==="checking"));
      // The old checkbox still persists settings and suppresses audio in both binaries.
      await page.locator("label:has(#sSnd)").click();await until(page,()=>settings().sound===false);
      await page.evaluate(()=>audioNotes.length=0);await page.locator("#sTest").click();await delay(180);
      assert.equal(await page.evaluate(()=>audioNotes.length),0);assert.deepEqual(errors,[]);
      await page.close();
    }
    console.log("OK: actual main window sound settings, checking SoundStudio & journal-only interface, persistent mute and scheme.");
  }finally{if(browser)await browser.close();await servers.close();fs.rmSync(tmp,{recursive:true,force:true});}
})().catch(err=>{console.error(err);process.exitCode=1;});
