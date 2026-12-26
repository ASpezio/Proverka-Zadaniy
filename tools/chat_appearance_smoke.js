"use strict";
// Real Chromium popup + temporary devserver profile; no production data, microphone or provider.
const assert=require("node:assert/strict"),fs=require("node:fs"),os=require("node:os"),path=require("node:path");
const servers=require("./audit_smoke_server")(),{chromium}=require("playwright");
const until=async(page,fn,arg)=>{for(let i=0;i<100;i++){if(await page.evaluate(fn,arg))return;await new Promise(r=>setTimeout(r,70));}throw Error("Appearance did not settle: "+fn);};
(async()=>{
  const tmp=fs.mkdtempSync(path.join(os.tmpdir(),"pv-chat-look-")), shots=process.env.PV_SCREENSHOTS;
  let browser;
  try {
    const {base,api}=await servers.server(tmp);
    await api("set_settings",{settings:{chat_layout:"window",font_ui:"Golos Text",font_head:"Bitter",font_size:18}});
    browser=await chromium.launch({headless:true,args:["--no-sandbox"]});
    const ctx=await browser.newContext({viewport:{width:900,height:720},reducedMotion:"reduce"}), main=await ctx.newPage();
    await main.goto(base); await until(main,()=>typeof S!=="undefined"&&S.state?.settings);
    const popped=ctx.waitForEvent("page");await main.evaluate(()=>openChat());const chat=await popped;
    await chat.waitForSelector(".chat-empty");
    if(shots)fs.mkdirSync(shots,{recursive:true});
    const report=[];
    for(const theme of ["paper","midnight"])for(const skin of await main.evaluate(()=>STYLES.map(s=>s.id))){
      const before=await main.evaluate(({theme,skin})=>{
        applyTheme(theme,skin);applyFonts({...settings(),font_ui:"Golos Text",font_head:"Bitter",font_size:18});
        const expected=currentChatTheme();
        const field=document.createElement("textarea");field.className="input";document.getElementById("app").append(field);
        const cs=getComputedStyle(field);const result={skin,panel:cs.backgroundColor,field:cs.color,font:cs.fontFamily,dark:expected.dark,paper:expected.vars["--paper-2"],muted:expected.vars["--ink-2"]};field.remove();return result;
      },{theme,skin});
      await until(chat,({skin,paper,dark})=>document.documentElement.dataset.skin===skin&&document.documentElement.hasAttribute("data-dark")===dark&&document.documentElement.style.getPropertyValue("--paper-2")===paper,before);
      const after=await chat.evaluate(()=>{const root=document.documentElement,field=document.getElementById("composer"),cs=getComputedStyle(field),panel=getComputedStyle(document.getElementById("composerPanel"));return{field:cs.color,bg:cs.backgroundColor,font:cs.fontFamily,fs:cs.fontSize,muted:getComputedStyle(document.querySelector(".chat-empty p")).color,head:getComputedStyle(document.querySelector(".chat-empty h1")).fontFamily,h:field.scrollHeight,radius:getComputedStyle(document.getElementById("presetsToggle")).borderRadius,panel:panel.backgroundColor};
      });
      assert.equal(after.bg,before.panel,theme+"/"+skin+" composer background");assert.equal(after.field,before.field,theme+"/"+skin+" composer text");assert.equal(after.font,before.font);assert.equal(after.fs,"18px");assert.match(after.head,/Bitter/);
      if(skin==="terminal"){assert.notEqual(after.panel,"rgb(255, 255, 255)");assert.equal(after.radius,"0px");assert.equal(after.muted,"rgb(43, 210, 87)");}
      await chat.evaluate(async()=>document.fonts.ready);if(shots) await chat.screenshot({path:path.join(shots,theme+"-"+skin+".png")});
      report.push({theme,skin,...after});
    }
    const imported=await api("font_save",{file:"appearance-test.woff",b64:fs.readFileSync("ui/fonts/Inter-Regular.woff").toString("base64")});
    await main.evaluate(async f=>{await saveSettings({font_ui:"Шрифт проверки",custom_fonts:[{id:"Шрифт проверки",file:f,kind:"sans"}]});await loadCustomFonts();applyFonts();},imported.file);
    await until(chat,()=>[...document.fonts].some(f=>f.family.includes("Шрифт проверки")&&f.status==="loaded"));
    assert.match(await chat.locator("#composer").evaluate(el=>getComputedStyle(el).fontFamily),/Шрифт проверки/);
    await main.evaluate(()=>{S.state.settings.custom_styles=[{id:"test-round",name:"Тест",base:"notebook",opts:{btn:"pill",radius:20,border:3,pattern:"dots",caps:true}}];applyTheme("midnight","test-round");applyPerfUi({...settings(),animations:false,perf:{effects:false}});});
    await until(chat,()=>document.documentElement.getAttribute("data-cstyle")==="chat-local"&&document.body.classList.contains("no-fx")&&document.body.classList.contains("no-anim"));
    assert.deepEqual(await chat.locator("#composer").evaluate(el=>[getComputedStyle(el).borderRadius,getComputedStyle(el).borderTopWidth]),["999px","3px"]);
    await main.evaluate(()=>{applyTheme("paper","liquid");applyPerfUi({...settings(),animations:false,perf:{effects:true}});syncGlass(17);});
    await until(chat,()=>document.documentElement.hasAttribute("data-glass")&&getComputedStyle(document.body).getPropertyValue("--glass-clear").trim()==="17");
    assert.ok(!(await chat.locator("html").getAttribute("data-cstyle")));
    await main.evaluate(()=>syncGlass(0));await until(chat,()=>!document.documentElement.hasAttribute("data-glass")&&getComputedStyle(document.body).getPropertyValue("--glass-clear").trim()==="0");
    await main.evaluate(()=>applyTheme("midnight","terminal"));await until(chat,()=>document.documentElement.dataset.skin==="terminal");await chat.setViewportSize({width:420,height:440});await chat.locator("#historyToggle").click();
    assert.ok(await chat.locator("#historyClose").isVisible());await chat.locator("#historyClose").click();
    assert.ok(await chat.locator("#send").isVisible());assert.ok(await chat.locator("#composer").isVisible());assert.ok(await chat.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));
    await chat.locator("#sttSettings").click();await chat.locator("#modal[open]").waitFor();
    assert.equal(await chat.locator("#modal").evaluate(el=>getComputedStyle(el).backgroundColor),"rgb(6, 16, 6)");
    assert.equal(await chat.locator("#dictationMode").evaluate(el=>getComputedStyle(el).color),"rgb(57, 255, 106)");
    assert.ok(await chat.locator("#modalCancel").isVisible());await chat.locator("#modalCancel").click();
    if(shots){await chat.screenshot({path:path.join(shots,"terminal-small.png")});fs.writeFileSync(path.join(shots,"computed.json"),JSON.stringify(report,null,2));}
    console.log("OK: 13 real skins × 2 palettes; live popup body, controls, heading and 18px text, custom imported font, custom shape, glass 17→0, effects disabled, small window, dictation modal.");
  }finally{if(browser)await browser.close();await servers.close();fs.rmSync(tmp,{recursive:true,force:true});}
})().catch(e=>{console.error(e);process.exitCode=1;});
