// Настоящие кнопки Chromium + отдельный профиль Rust. Только пустые журналы;
// неисправность сохранения/статуса имитируется на границе одного запроса.
"use strict";
const assert=require("node:assert/strict"), fs=require("node:fs"), os=require("node:os"), path=require("node:path");
const {chromium}=require("playwright"), pool=require("./audit_smoke_server")();
const temp=fs.mkdtempSync(path.join(os.tmpdir(),"pv-welcome-"));
(async()=>{
  let browser;
  try {
    browser=await chromium.launch({executablePath:process.env.CHROMIUM ||process.env.PV_CHROMIUM || undefined});
    const page=await browser.newPage({viewport:{width:1250,height:850},reducedMotion:"reduce"});
    page.setDefaultTimeout(7500);
    const errors=[],writes=[],network=[];
    page.on("pageerror",error=>errors.push(String(error)));
    page.on("request",r=>{
      const u=new URL(r.url());
      if(u.pathname.startsWith("/api/"))writes.push(u.pathname.slice(5));
      if(!["localhost","127.0.0.1"].includes(u.hostname)&&["http:","https:"].includes(u.protocol))network.push(u.origin);
    });
    const checkScreen=async()=> {
      const dims=await page.locator(".fr-overlay.on .modal").evaluate(el=>{
        const body=el.querySelector(".modal-body"),r=el.getBoundingClientRect();
        return {spill:body.scrollWidth-body.clientWidth, left:r.left, right:innerWidth-r.right, bottom:innerHeight-r.bottom};
      });
      assert.ok(dims.spill<=1&&dims.left>=0&&dims.right>=0&&dims.bottom>=0,JSON.stringify(dims));
    };
    const shot=async(name)=>{if(process.env.PV_EVIDENCE_DIR){
      fs.mkdirSync(process.env.PV_EVIDENCE_DIR,{recursive:true});
      await page.screenshot({path:path.join(process.env.PV_EVIDENCE_DIR,name),animations:"disabled"});
    }};
    const src=await pool.server(path.join(temp,"first"));
    const state=()=>src.api("state");
    await src.api("set_settings",{settings:{onboarded:false,updates:{mode:"manual"},look_style:"notebook",sound:false}});
    const show=async()=>{await page.goto(src.base+"/?firstrun=1");await page.locator(".fr-overlay.on h3").waitFor();};
    const next=()=>page.locator("#frOk").click();
    const close=()=>page.locator(".fr-overlay").waitFor({state:"detached"});
    await show();
    assert.equal(await page.locator('input[name="frRoute"]').count(),2);
    await checkScreen(); await shot("01-full-desktop.png");
    if(process.env.PV_EVIDENCE_DIR)await page.locator(".fr-overlay.on .modal").screenshot({
      path:path.join(process.env.PV_EVIDENCE_DIR,"first-run-dialog.png"),animations:"disabled"
    });
    await next();
    assert.equal(await page.locator("#frOk").isDisabled(),true);
    await page.check('[name=frV][value=on]');
    await page.keyboard.press("Escape");await close();
    assert.equal((await state()).settings.onboarded,false);
    assert.equal((await src.api("vault_status")).on,false);
    await show();await page.locator(".fr-other summary").click();await page.click("#frAdvanced");
    await page.locator("#drawer.on #sFirstRun").waitFor();await close();
    await page.click("#sFirstRun");await page.check('[name=frRoute][value=journal]');
    await next();assert.equal(await page.locator("#frModelSetup").count(),0);
    await page.check('[name=frV][value=off]');
    await page.click("#frBack");assert.equal(await page.locator('[name=frRoute][value=journal]').isChecked(),true);
    await next();assert.equal(await page.locator('[name=frV][value=off]').isChecked(),true);
    await page.route("**/api/set_settings",r=>r.fulfill({status:500,json:{error:"Тест сбоя записи"}}));
    await next();await page.locator("#frError").filter({hasText:"Не удалось сохранить"}).waitFor();
    assert.equal((await state()).settings.onboarded,false);
    await page.unroute("**/api/set_settings");await next();await close();
    await page.locator("#jNewGroup").waitFor();
    assert.equal((await state()).settings.first_run_route,"journal");
    await page.reload();await page.locator("#jNewGroup").waitFor();
    assert.equal(await page.locator(".fr-overlay").count(),0);
    const journal=await src.api("journal");assert.equal(journal.groups.length,0);
    assert.equal((await state()).tasks.length,0);assert.equal((await state()).works.length,0);

    await src.api("set_settings",{settings:{onboarded:false,first_run_route:"tasks",look_style:"notebook",theme:"graphite"}});
    await page.setViewportSize({width:420,height:720});await show();
    await page.route("**/api/vault_status",r=>r.fulfill({status:503,json:{error:"Тест чтения"}}));
    await show();await next();assert.equal(await page.locator("#frOk").isDisabled(),true);
    await page.unroute("**/api/vault_status");await page.click("#frRetry");await page.locator('[name=frV]').first().waitFor();
    await checkScreen();await shot("02-choice-narrow.png");
    await page.click("#frModelSetup");await page.locator("[data-profile=ollama]").click();
    await page.locator("#msUrl").waitFor();assert.equal(await page.locator("#msUrl").inputValue(),"http://localhost:11434");
    await page.keyboard.press("Escape");await page.locator("#msPanel").waitFor({state:"detached"});
    assert.equal((await state()).settings.onboarded,false);
    await page.check('[name=frV][value=on]');await next();
    await page.locator("#enCopy").waitFor();await page.keyboard.press("Escape");
    await close();await page.locator("#photoTaskBtn").waitFor();
    assert.equal((await src.api("vault_status")).on,true);assert.equal((await state()).settings.first_run_route,"tasks");

    await page.click("#setBtn");await page.click("#sFirstRun");await next();
    await page.getByText("Шифрование уже включено.",{exact:true}).waitFor();assert.equal(await page.locator("[name=frV]").count(),0);
    await page.click("#frSkip");await close();
    assert.equal((await src.api("vault_status")).on,true);
    for (const style of ["notebook","liquid","glass","fluent","swiss","soft","brutal","news","terminal","neon","archive","orbit","draft"]) {
      await src.api("set_settings",{settings:{onboarded:false,look_style:style}});
      await show();await checkScreen();await next();await checkScreen();
      assert.equal(await page.locator("#frOk").isEnabled(),true);
    }
    await page.goto("about:blank");await src.stop();
    const restarted=await pool.server(path.join(temp,"first"));
    assert.equal((await restarted.api("state")).settings.first_run_route,"tasks");
    assert.equal((await restarted.api("vault_status")).on,true);
    const gated=["set_app_mode","vault_disable","test_provider","list_models","start_check","journal_set","operation_apply","data_dir_move","subject_install"];
    assert.deepEqual(writes.filter(x=>gated.includes(x)),[]);
    assert.deepEqual(network,[]);assert.deepEqual(errors,[]);
    console.log("OK — two steps, both routes, 1250/420px, Escape/back/postpone, advanced/reopen, read+write errors/retry, encryption opt-in/recovery, no model request, no fabricated grades, 13 styles and durable choice after Rust restart.");
  }finally{if(browser)await browser.close();await pool.close();fs.rmSync(temp,{recursive:true,force:true});}
})().catch(err=>{console.error(err);process.exitCode=1;});
