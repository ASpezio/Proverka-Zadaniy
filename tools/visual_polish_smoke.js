// Проверка живого каталога оформления и первого запуска на отдельном профиле.
"use strict";
const assert=require("node:assert/strict"),fs=require("node:fs"),os=require("node:os"),path=require("node:path");
const {chromium}=require("playwright"),pool=require("./audit_smoke_server")();
const temp=fs.mkdtempSync(path.join(os.tmpdir(),"pv-look-polish-"));
(async()=>{
  let browser;
  try {
    const {api,base}=await pool.server(path.join(temp,"profile"));
    await api("set_settings",{settings:{onboarded:true,sound:false,animations:true,updates:{mode:"manual"},look_style:"fluent",theme:"nord",font_size:18}});
    browser=await chromium.launch({executablePath:process.env.CHROMIUM ||process.env.PV_CHROMIUM || undefined});
    const page=await browser.newPage({viewport:{width:1250,height:850}});
    page.setDefaultTimeout(15000);
    const errors=[];
    page.on("pageerror",error=>errors.push(String(error)));
    const shot=async n=>{if(process.env.PV_EVIDENCE_DIR){fs.mkdirSync(process.env.PV_EVIDENCE_DIR,{recursive:true});await page.screenshot({path:path.join(process.env.PV_EVIDENCE_DIR,n),animations:"disabled"});}};
    await page.goto(base);await page.locator("#view .page-head").waitFor();
    assert.equal(await page.locator("#view").evaluate(n=>getComputedStyle(n).animationDuration),"0.2s");
    await page.click("#lookBtn");
    const modal=page.locator(".look-modal");
    await modal.waitFor();await shot("04-after-appearance.png");
    const bounds=()=>modal.evaluate(n=>{
      const r=n.getBoundingClientRect(),body=n.querySelector(".modal-body");
      return {horizontalOverflow:body.scrollWidth-body.clientWidth,left:Math.round(r.left),right:Math.round(innerWidth-r.right),bottom:Math.round(innerHeight-r.bottom)};
    });
    const check=async(x)=>{const v=await bounds();assert.ok(v.horizontalOverflow<=1&&v.left>=0&&v.right>=0&&v.bottom>=0,x+": "+JSON.stringify(v));};
    const jump=async id=>{
      await page.click('[data-look-jump="'+id+'"]');
      await page.waitForFunction(id=>{const el=document.querySelector("#"+id),body=el.closest(".modal-body"),r=el.getBoundingClientRect(),b=body.getBoundingClientRect();return document.activeElement===el&&r.top>=b.top-1&&r.bottom<=b.bottom+1;},id);
    };
    await jump("lkColors");
    const select=async id=>{await page.click('.look-modal [data-th="'+id+'"]');await page.waitForFunction(id=>document.documentElement.dataset.theme===id,id);};
    await select("inkwell");await shot("05-inkwell-theme.png");await select("basalt");await shot("06-basalt-theme.png");
    // Контраст фактических цветов новой палитры на реальной поверхности стиля.
    const contrast=await page.evaluate(()=>{
      const rgb=s=>s.match(/[\d.]+/g).slice(0,3).map(Number);
      const lum=c=>rgb(c).reduce((a,v,i)=>a+[.2126,.7152,.0722][i]*(v/255<=.04045?v/255/12.92:((v/255+.055)/1.055)**2.4),0);
      const ratio=(a,b)=>{const x=lum(a),y=lum(b);return (Math.max(x,y)+.05)/(Math.min(x,y)+.05);};
      const card=document.querySelector(".st-card"),small=getComputedStyle(card.querySelector("small")).color;
      return ratio(small,getComputedStyle(card).backgroundColor);
    });
    assert.ok(contrast>=4.5,contrast);
    await jump("lkFonts");await page.setViewportSize({width:320,height:680});await check("320");await shot("07-fonts-narrow.png");
    await jump("lkStyles");await shot("08-catalog-narrow.png");
    // 13 × 2 × 3, на фактических элементах всех стилей. Непалитровые
    // стили сохраняют собственные цвета независимо от выбранной схемы.
    const styles=["notebook","liquid","glass","fluent","swiss","soft","brutal","news","terminal","neon","archive","orbit","draft"];
    for(const style of styles){
      await page.setViewportSize({width:1250,height:850});
      await jump("lkStyles");await page.click('[data-st="'+style+'"]');
      await page.waitForFunction(id=>document.documentElement.dataset.skin===id,style);
      const enabled=await page.locator("#lkPalGrid").evaluate(n=>!n.inert);
      for(const theme of ["inkwell","basalt"]){
        if(enabled){await jump("lkColors");await select(theme);}
        else assert.equal(await page.locator("#lkPalNote").isVisible(),true);
        for(const width of [1250,420,320]){await page.setViewportSize({width,height:width===1250?850:680});await check(style+"/"+theme+"/"+width);}
      }
    }
    await page.setViewportSize({width:1250,height:850});
    await page.click("#lkClose");await modal.waitFor({state:"detached"});
    // На последнем шаге выбор темы меняет образец, но не профиль до подтверждения.
    await page.click("#setBtn");await page.click("#sFirstRun");await page.locator(".fr-overlay.on").waitFor();
    const next=()=>page.click("#frOk");
    await next();await page.check('[name=frV][value=off]');await next();
    await next();await page.locator("#frTheme").waitFor();
    await page.selectOption("#frStyle","fluent");await page.selectOption("#frTheme","inkwell");
    await page.selectOption("#frStyle","terminal");assert(await page.locator("#frTheme").isDisabled());
    await page.selectOption("#frStyle","fluent");assert.equal(await page.locator("#frTheme").inputValue(),"inkwell");
    await page.selectOption("#frTheme","basalt");await page.setViewportSize({width:420,height:680});
    assert.equal(await page.locator("#frPreview").evaluate(n=>getComputedStyle(n).color),"rgb(237, 242, 250)");
    const stage=page.locator(".fr-stage");
    const old=(await api("state")).settings.theme;
    await shot("09-wizard-palette.png");
    await page.click("#frBack");await next();assert.equal(await page.locator("#frTheme").inputValue(),"basalt");
    assert.equal(await stage.evaluate(n=>getComputedStyle(n).animationDuration),"0.16s");
    await page.emulateMedia({reducedMotion:"reduce"});assert.equal(await stage.evaluate(n=>getComputedStyle(n).animationName),"none");
    await page.emulateMedia({reducedMotion:"no-preference"});await page.evaluate(()=>document.body.classList.add("no-anim"));assert.equal(await stage.evaluate(n=>getComputedStyle(n).animationName),"none");
    await page.evaluate(()=>{document.body.classList.remove("no-anim");document.body.classList.add("no-fx");});assert.equal(await stage.evaluate(n=>getComputedStyle(n).animationName),"none");
    await page.evaluate(()=>document.body.classList.remove("no-fx"));
    assert.equal((await api("state")).settings.theme,old);
    await page.selectOption("#frTheme","inkwell");await page.click("#frSkip");
    await page.locator(".fr-overlay").waitFor({state:"detached"});
    assert.equal((await api("state")).settings.theme,old);
    await page.setViewportSize({width:1250,height:850});
    await page.click("#setBtn");await page.click("#sFirstRun");await next();await page.check('[name=frV][value=off]');await next();await next();
    await page.selectOption("#frStyle","fluent");await page.selectOption("#frTheme","inkwell");await next();
    await page.locator(".fr-overlay").waitFor({state:"detached"});
    assert.equal((await api("state")).settings.theme,"inkwell");await page.reload();
    await page.waitForFunction(()=>document.documentElement.dataset.theme==="inkwell");
    await api("set_settings",{settings:{
      look_style:"sprobe",theme:"tprobe",
      custom_styles:[{id:"sprobe",name:"Проверочный стиль",base:"archive",opts:{}}],
      custom_themes:[{id:"tprobe",name:"Проверочная цветовая схема",c:{paper:"#f6f7f8",ink:"#152b40",cover:"#182638",accent:"#314e99",pen:"#ab2338"}}]
    }});
    await page.reload();await page.waitForFunction(()=>document.documentElement.dataset.cstyle==="sprobe");
    await page.click("#setBtn");await page.click("#sFirstRun");await next();await page.check('[name=frV][value=off]');await next();await next();
    assert.equal(await page.locator("#frStyle").inputValue(),"sprobe");
    assert.equal(await page.locator("#frTheme").inputValue(),"tprobe");
    await page.selectOption("#frTheme","basalt");await page.selectOption("#frTheme","tprobe");
    assert.equal(await page.locator("#frPreview").evaluate(n=>getComputedStyle(n).color),"rgb(21, 43, 64)");
    await page.click("#frSkip");await page.locator(".fr-overlay").waitFor({state:"detached"});
    assert.equal((await api("state")).settings.theme,"tprobe");
    assert.deepEqual(errors,[]);
    console.log("OK — каталог 13×2×3, переходы по разделам с переводом фокуса, новые схемы, контраст подписи",contrast.toFixed(2),", выключение анимации, выбор в мастере/отмена/сохранение/повторный запуск.");
  }finally{if(browser)await browser.close();await pool.close();fs.rmSync(temp,{recursive:true,force:true});}
})().catch(err=>{console.error(err);process.exitCode=1;});
