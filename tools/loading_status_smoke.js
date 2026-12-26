// Проверка реальных кнопок с задержкой одного IPC-запроса, только временный профиль.
"use strict";
const assert=require("node:assert/strict"),fs=require("node:fs"),os=require("node:os"),path=require("node:path");
const {chromium}=require("playwright"),pool=require("./audit_smoke_server")();
const temp=fs.mkdtempSync(path.join(os.tmpdir(),"pv-loading-"));
(async()=>{
  let browser;
  try {
    const src=await pool.server(path.join(temp,"profile"));
    const {api,base}=src;
    await api("set_settings",{settings:{onboarded:true,sound:false,animations:false,updates:{mode:"manual"}}});
    const archive=path.join(temp,"synthetic.proverka");
    await api("export_all",{path:archive,parts:{settings:true,curriculum:false,session:false,journal:false,results:false,looks:false,files:false}});
    await api("backup_now");
    browser=await chromium.launch({executablePath:process.env.CHROMIUM ||process.env.PV_CHROMIUM || undefined});
    const page=await browser.newPage({viewport:{width:1250,height:850},reducedMotion:"reduce"});
    page.setDefaultTimeout(12000);
    const errors=[],writes=[];
    page.on("pageerror",e=>errors.push(String(e)));
    page.on("request",r=>writes.push(new URL(r.url()).pathname));
    await page.goto(base);await page.locator("#view .page-head").waitFor();
    const status=page.locator("#actionStatus.show");
    const hidden=()=>status.waitFor({state:"detached"});
    const visible=async(expected)=>{await status.waitFor();assert.match(await status.textContent(),expected);assert.equal(await status.getAttribute("role"),"status");};
    const settings=async()=>{await page.click("#setBtn");await page.locator("#drawer.on #sFirstRun").waitFor();};
    const hold=async(method,error)=>{
      let reached,release;
      const request=new Promise(resolve=>{reached=resolve;}),gate=new Promise(resolve=>{release=resolve;});
      const intercept=async r=>{reached();await gate;if(error)await r.fulfill({status:503,json:{error}});else await r.continue();};
      await page.route("**/api/"+method,intercept,{times:1});
      return {request,release};
    };
    // Oбычная быстрая операция не оставляет ни таймера, ни мигающего статуса.
    assert.equal(await page.evaluate(async()=>{
      const el=document.querySelector("#actionStatus");
      const shown=[];
      const ob=new MutationObserver(()=>{if(el.classList.contains("show"))shown.push(el.textContent);});
      ob.observe(el,{attributes:true});
      await withPendingAction("quick-test","Быстрая операция",()=>Promise.resolve());
      await new Promise(resolve=>setTimeout(resolve,500));ob.disconnect();
      return shown.length;
    }),0);
    // Независимые запросы не стирают друг другу состояние, даже при исключении.
    const overlap=await page.evaluate(async()=>{
      let end,fail;
      const a=withPendingAction(Symbol(),"Первое",()=>new Promise(r=>{end=r;}));
      const b=withPendingAction(Symbol(),"Второе",()=>new Promise((_,r)=>{fail=r;})).catch(()=>{});
      await new Promise(r=>setTimeout(r,450));
      const label=()=>document.querySelector("#actionStatus.show")?.textContent.trim();
      const together=label();end();await a;const left=label();fail(Error("Отказ"));await b;
      return [together,left,label()];
    });
    assert.deepEqual(overlap,["Первое · Второе","Второе",undefined]);
    let slow=await hold("app_info");
    await page.click("#setBtn");await slow.request;await visible(/Открываю настройки/);
    slow.release();await page.locator("#drawer.on #sFirstRun").waitFor();await hidden();
    slow=await hold("set_settings","Тест сбоя настроек");
    await page.click("label:has(#sSnd) .track");await slow.request;await visible(/Сохраняю настройки/);
    slow.release();await page.locator(".toast.err").filter({hasText:"Тест сбоя настроек"}).waitFor();await hidden();
    assert.equal(await page.locator("#sSnd").isChecked(),false);
    assert(await page.locator("#sSnd").isEnabled());

    slow=await hold("vault_status");
    await page.click("#sFirstRun");await slow.request;await visible(/первоначальную настройку/);
    slow.release();await page.locator(".fr-overlay.on").waitFor();await hidden();
    await page.click("#frSkip");await page.locator(".fr-overlay").waitFor({state:"detached"});
    await settings();await page.locator("#bkList [data-bk]").first().waitFor();

    slow=await hold("backup_now");
    await page.click("#bkNow");await slow.request;await visible(/Создаю резервную копию/);
    assert(await page.locator("#bkNow").isDisabled());
    slow.release();await hidden();
    const saved=page.locator(".modal-veil.on").filter({has:page.getByRole("heading",{name:"Резервная копия",exact:true})});
    await saved.waitFor();await saved.getByRole("button",{name:"Закрыть",exact:true}).click();
    await saved.waitFor({state:"detached"});
    await page.locator("#bkList [data-bk]").first().click();await page.locator(".ask-veil.on [data-a='0']").click();await hidden();
    assert.equal(writes.filter(x=>x==="/api/backup_restore").length,0);
    slow=await hold("backup_restore","Тест сбоя восстановления");
    await page.locator("#bkList [data-bk]").first().click();await page.locator(".ask-veil.on [data-a='1']").click();
    await slow.request;await visible(/Восстанавливаю данные/);slow.release();await hidden();
    await page.locator(".toast.err").filter({hasText:"Тест сбоя восстановления"}).waitFor();
    assert(await page.locator("#bkList [data-bk]").first().isEnabled());

    slow=await hold("import_inspect");
    page.once("dialog",d=>d.accept(archive));
    await page.click("#sImp");await slow.request;await visible(/Читаю сведения о файле импорта/);slow.release();
    await page.locator("#impGo").waitFor();await hidden();
    await page.keyboard.press("Escape");await page.locator("#impGo").waitFor({state:"detached"});
    assert.equal(writes.filter(x=>x==="/api/import_all").length,0);
    assert.deepEqual(errors,[]);
    console.log("OK — задержка для быстрых действий, два параллельных ожидания, настройки, первый запуск, резервная копия, отмена и ошибка восстановления, чтение импорта и отмена без записи.");
  }finally{if(browser)await browser.close();await pool.close();fs.rmSync(temp,{recursive:true,force:true});}
})().catch(err=>{console.error(err);process.exitCode=1;});
