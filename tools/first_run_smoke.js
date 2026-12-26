// Настоящие кнопки Chromium + отдельный профиль Rust. Только временные журналы и синтетические записи;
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
    const chooseStore=async(target)=>{
      await page.check('[name=frStorage][value='+target+']');await next();await page.locator("#frStyle").waitFor();
    };
    const storage=async()=>(await src.api("journal_storage_status")).backend;
    await show();
    assert.equal(await page.locator('input[name="frRoute"]').count(),2);
    await checkScreen(); await shot("01-full-desktop.png");
    if(process.env.PV_EVIDENCE_DIR)await page.locator(".fr-overlay.on .modal").screenshot({
      path:path.join(process.env.PV_EVIDENCE_DIR,"first-run-dialog.png"),animations:"disabled"
    });
    await next();await shot("02-protection-desktop.png");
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
    await next();
    assert.equal(await page.locator('[name=frStorage][value=keep]').isChecked(),true);
    assert.equal(await storage(),"json");await checkScreen();await shot("03-storage-json-or-sqlite.png");
    await chooseStore("sqlite");await page.selectOption("#frStyle","terminal");
    await page.locator("#frSize").focus();await page.keyboard.press("End");
    assert.equal(await page.locator("#frPreview").evaluate(n=>getComputedStyle(n).fontSize),"18px");
    assert.equal(await page.locator("#frPreview").evaluate(n=>n.dataset.style),"terminal");
    assert.notEqual(await page.locator("#frPreview").evaluate(n=>getComputedStyle(n).color),await page.locator("#frContent").evaluate(n=>getComputedStyle(n).color));
    assert.equal(await storage(),"json");assert.equal((await state()).settings.look_style,"notebook");await shot("04-appearance-summary.png");
    await page.click("#frBack");assert.equal(await page.locator('[name=frStorage][value=sqlite]').isChecked(),true);
    await next();assert.equal(await page.locator("#frStyle").inputValue(),"terminal");
    await page.route("**/api/set_settings",r=>r.fulfill({status:500,json:{error:"Тест сбоя записи"}}));
    await next();await page.locator("#frError").filter({hasText:"Не удалось сохранить"}).waitFor();
    assert.equal((await state()).settings.onboarded,false);
    assert.equal(await storage(),"json");assert.equal((await state()).settings.look_style,"notebook");
    await page.unroute("**/api/set_settings");await next();await close();
    await page.locator("#jNewGroup").waitFor();
    assert.equal((await state()).settings.first_run_route,"journal");
    await page.reload();await page.locator("#jNewGroup").waitFor();
    assert.equal(await page.locator(".fr-overlay").count(),0);
    assert.equal(await storage(),"sqlite");assert.equal((await state()).settings.look_style,"terminal");
    assert.equal((await state()).settings.font_size,18);
    const journal=await src.api("journal");assert.equal(journal.groups.length,0);
    assert.equal((await state()).tasks.length,0);assert.equal((await state()).works.length,0);

    const params={group:"Формат",names:["Тестовый Студент"]};
    const plan=await src.api("operation_preview",{target:"journal_roster",params});
    await src.api("operation_apply",{target:"journal_roster",params,revision:plan.revision});
    await src.api("journal_topic",{group:params.group,code:"ПР1",topic:{kind:"work",issued:"2026-09-01"}});
    await src.api("journal_set",{group:params.group,student:params.names[0],code:"ПР1",grade:5,comment:"Первый запуск"});
    const records=await src.api("journal");
    await page.click("#setBtn");await page.click("#sFirstRun");await next();
    assert.equal(await page.locator('[name=frV][value=on]').isDisabled(),true);
    await page.check('[name=frV][value=off]');await next();await chooseStore("json");
    await page.selectOption("#frStyle","archive");await page.keyboard.press("Escape");await close();
    assert.equal(await storage(),"sqlite");assert.equal((await state()).settings.look_style,"terminal");
    await page.click("#setBtn");await page.click("#sFirstRun");await next();await page.check('[name=frV][value=off]');await next();await chooseStore("keep");await next();await close();
    assert.equal(await storage(),"sqlite");assert.deepEqual(await src.api("journal"),records);
    await page.click("#setBtn");await page.click("#sFirstRun");await next();await page.check('[name=frV][value=off]');await next();await chooseStore("json");
    await page.route("**/api/journal_storage_switch",r=>r.fulfill({status:503,json:{error:"Тест недоступного хранилища"}}));
    await next();await page.locator("#frError").filter({hasText:"Тест недоступного хранилища"}).waitFor();
    assert.equal(await storage(),"sqlite");await page.unroute("**/api/journal_storage_switch");await next();await close();
    assert.equal(await storage(),"json");assert.deepEqual(await src.api("journal"),records);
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
    assert.equal(await page.locator('[name=frStorage][value=sqlite]').isDisabled(),true);
    await shot("03-storage-protection-narrow.png");await chooseStore("keep");assert.equal((await src.api("vault_status")).on,false);await next();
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
      assert.equal(await page.locator("#frOk").isEnabled(),true);await next();await checkScreen();
      assert.equal(await page.locator('[name=frStorage][value=sqlite]').isDisabled(),true);
      await chooseStore("keep");await checkScreen();assert.equal(await page.locator("#frStyle").inputValue(),style);
    }
    await src.api("set_settings",{settings:{look_style:"sprobe",custom_styles:[{id:"sprobe",name:"Тестовый стиль",base:"archive",opts:{}}]}});
    await page.setViewportSize({width:320,height:570});await show();
    assert.match(await page.locator("#lookState .st-sw").getAttribute("title"),/Тестовый стиль/);
    await checkScreen();await next();await checkScreen();await next();await checkScreen();await chooseStore("keep");await checkScreen();
    assert.equal(await page.locator("#frStyle").inputValue(),"sprobe");
    assert.match(await page.locator("#frLookSummary").textContent(),/Тестовый стиль/);
    await page.click("#frSkip");await close();
    await page.goto("about:blank");await src.stop();
    const restarted=await pool.server(path.join(temp,"first"));
    assert.equal((await restarted.api("state")).settings.first_run_route,"tasks");
    assert.equal((await restarted.api("vault_status")).on,true);
    assert.equal((await restarted.api("journal_storage_status")).backend,"json");
    assert.deepEqual(await restarted.api("journal"),records);
    const gated=["set_app_mode","vault_disable","test_provider","list_models","start_check","journal_set","operation_apply","data_dir_move","subject_install"];
    assert.deepEqual(writes.filter(x=>gated.includes(x)),[]);
    assert.deepEqual(network,[]);assert.deepEqual(errors,[]);
    console.log("OK — both routes, JSON ↔ SQLite, lossless synthetic records, rollback on failure, skip/cancel/back, style and font preview, 1250/420px, Escape/back/postpone, advanced/reopen, read+write errors/retry, encryption opt-in/recovery, no model request, no fabricated grades, 13 styles and durable choice after Rust restart.");
  }finally{if(browser)await browser.close();await pool.close();fs.rmSync(temp,{recursive:true,force:true});}
})().catch(err=>{console.error(err);process.exitCode=1;});
