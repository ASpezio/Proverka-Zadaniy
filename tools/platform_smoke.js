// node tools/platform_smoke.js: настройки, ответы серверов и отмена обновления.
// Только временный профиль, локальные моки; ни скачивания EXE, ни установки.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const http = require("node:http");
const os = require("node:os");
const path = require("node:path");
const {once} = require("node:events");
const {chromium} = require("playwright");

(async () => {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), "pv-platform-"));
  const {server, close} = require("./audit_smoke_server")();
  const fake = http.createServer(async (req, res) => {
    let body = "";
    req.setEncoding("utf8");
    for await (const chunk of req) body += chunk;
    const send = (json, code = 200) => {
      res.writeHead(code, {"Content-Type":"application/json"});
      res.end(JSON.stringify(json));
    };
    if (req.url === "/first/v1/models") return send({data:[{id:"alpha"}, {id:"beta"}]});
    if (req.url === "/first/api/v0/models") return send({data:[{id:"alpha", loaded_context_length:32768}]});
    if (req.url === "/first/v1/chat/completions") return send({choices:[{message:{content:"Готов"}}]});
    if (req.url.startsWith("/second/")) return send({message:"Нет ответа модели"});
    if (req.url.startsWith("/busy/")) return send({message:"Сервис занят"}, 503);
    if (req.url === "/learn/login/token.php") return send({token:"fixture"});
    if (req.url.startsWith("/learn/webservice/rest/server.php?")) {
      const params = new URLSearchParams(body);
      if (params.get("wstoken") === "fixture") {
        if (params.get("wsfunction") === "core_webservice_get_site_info")
          return send({sitename:"Учебный Moodle", fullname:"Демо", userid:2});
        if (params.get("wsfunction") === "core_enrol_get_users_courses") return send([{id:7, fullname:"Курс"}]);
      }
    }
    send({}, 404);
  });
  let browser, release;
  try {
    fake.listen(0, "127.0.0.1");
    await once(fake, "listening");
    const addr = "http://127.0.0.1:" + fake.address().port;
    const {api,base} = await server(temp);
    const providers = [
      {id:"lmstudio", kind:"lmstudio", name:"Первый", base_url:addr+"/first/v1", model:"alpha", num_ctx:4096},
      {id:"second", kind:"lmstudio", name:"Второй", base_url:addr+"/second/v1", model:"other-cloud", num_ctx:8192}
    ];
    await api("set_settings", {settings:{onboarded:true, providers, active_provider:"lmstudio", updates:{mode:"manual"}, sound:false, animations:false}});
    browser = await chromium.launch({executablePath:process.env.CHROMIUM || process.env.PV_CHROMIUM || undefined});
    const page = await browser.newPage({viewport:{width:1250,height:850}, reducedMotion:"reduce"});
    const errors = [];
    page.on("pageerror", e => errors.push(e.message));
    page.setDefaultTimeout(12000);
    await page.goto(base);
    await page.click('[data-view="model"]');
    await page.waitForFunction(() => S.detect && S.models.lmstudio?.length);
    assert.deepEqual(await page.evaluate(() => modelChoices().filter(x => x.p.id === "second").map(x => x.m)), ["other-cloud"]);
    assert.doesNotMatch(await page.textContent("#ctxzBox"), /Сейчас выбрана облачная/);

    // Модель ответила, когда преподаватель уже открыл другой профиль.
    const hold = new Promise(resolve => { release = resolve; });
    await page.route("**/api/test_provider", async route => {
      const response = await route.fetch();
      await hold;
      await route.fulfill({response});
    }, {times:1});
    const started = page.waitForRequest("**/api/test_provider");
    await page.click("#testProv");
    await started;
    await page.click('.prov[data-id="second"]');
    await page.waitForFunction(() => document.querySelector('#provEdit [data-f="name"]')?.value === "Второй");
    const received = page.waitForResponse("**/api/test_provider");
    release();
    await (await received).finished();
    await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
    assert.equal(await page.inputValue('#provEdit [data-f="num_ctx"]'), "8192");
    assert.equal(await page.textContent("#testRes"), "");
    assert.match(await page.textContent("#ctxzBox"), /Сейчас выбрана облачная/);
    await page.click("#testProv");
    await page.locator("#testRes .bad").waitFor();
    assert.match(await page.textContent("#testRes"), /не вернула текст/);
    await page.click('.prov[data-id="lmstudio"]');
    await page.waitForFunction(() => document.querySelector('#provEdit [data-f="name"]')?.value === "Первый");
    await page.click("#loadModels");
    await page.locator('[data-pickm="beta"]').waitFor();
    await page.click("#testProv");
    await page.locator("#testRes .ok").waitFor();
    assert.equal(await page.inputValue('#provEdit [data-f="num_ctx"]'), "32768");

    await page.click("#setBtn");
    await page.fill("#mwsUrl", addr+"/learn/my/");
    await page.fill("#mwsUser", "demo");
    await page.fill("#mwsPass", "demo");
    await page.click("#mwsGo");
    await page.locator("#mwsCheck").waitFor();
    await page.click("#mwsCheck");
    await page.locator(".toast").filter({hasText:"Связь есть, курсов: 1"}).waitFor();
    await assert.rejects(api("moodle_ws_connect",{url:addr+"/busy",token:"fixture"}), /503/);
    assert.equal((await api("state")).settings.moodle_ws.url, addr+"/learn");

    // Тот же релиз и тот же путь в приложении, что на скриншоте пользователя.
    // Данные профиля одноразовые; получение EXE и применение заменены локальными ответами.
    const realNotes = fs.readFileSync(path.join(__dirname, "../CHANGELOG.md"), "utf8")
      .match(/^## 2\.6\.2\s*\n([\s\S]*?)(?=\n## )/m)?.[1]?.trim();
    assert.ok(realNotes?.includes("**SmartArt.**"));
    const update = {available:true, current:"2.5.0", version:"2.6.2", last_check:1700000000,
      notes:realNotes + "\n\n• Дополнение\n\n<b data-note>Пример</b> и [ссылка](https://example.invalid/fixture)",
      url:"https://github.com/example/test.exe", size:29045555, digest:"sha256:fixture"};
    let payload, downloads = 0, installs = 0, applyRelease;
    await page.route("**/api/update_check", route => route.fulfill({json:update}));
    const downloading = new Promise(resolve => { release = resolve; });
    const applying = new Promise(resolve => { applyRelease = resolve; });
    await page.route("**/api/update_download", async route => {
      downloads++;
      payload = route.request().postDataJSON();
      await downloading;
      await route.fulfill({json:{script:"mock"}});
    });
    await page.route("**/api/update_apply", async route => {
      installs++; await applying;
      await route.fulfill({status:400, json:{error:"Установка отменена"}});
    });
    await page.click("#sUpdNow");
    const dialog = page.getByRole("dialog",{name:"Вышла версия 2.6.2"});
    await dialog.waitFor();
    assert.equal(await dialog.locator(".upd-text li b").first().innerText(),"SmartArt.");
    assert.equal(await dialog.locator(".upd-text li").count(),6);
    assert.equal(await dialog.locator(".upd-text a, .upd-text [data-note]").count(),0);
    assert.match(await dialog.locator(".upd-text").innerText(),/<b data-note>Пример<\/b>/);
    assert.doesNotMatch(await dialog.locator(".upd-text").innerText(),/\*\*/);
    await page.keyboard.press("Escape");
    await dialog.waitFor({state:"detached"});
    assert.equal(await page.evaluate(()=>document.activeElement?.id),"sUpdNow");
    await page.click("#sUpdNow");
    await dialog.waitFor();
    const layout = () => dialog.evaluate(d => {
      const body = d.querySelector(".modal-body"), footer = d.querySelector(".modal-foot"), b = body.getBoundingClientRect();
      const f = footer.getBoundingClientRect(), buttons = [...footer.querySelectorAll("button")];
      return b.height > 64 && b.bottom <= f.top + 1 && body.scrollWidth <= body.clientWidth + 1 &&
        b.left >= 0 && b.right <= innerWidth + 1 && f.bottom <= innerHeight + 1 &&
        buttons.every(el => {const r = el.getBoundingClientRect();return r.width >= 40 && r.left >= 0 && r.right <= innerWidth + 1;});
    });
    for (const [width,height] of [[1250,850],[556,493],[320,420]]) {
      await page.setViewportSize({width,height});
      for (const theme of ["paper","midnight"]) {
        await page.evaluate(id=>applyTheme(id,"notebook"), theme);
        assert.ok(await layout(), theme + " " + width + "x" + height);
      }
    }
    const body = dialog.locator(".modal-body");
    assert.ok(await body.evaluate(b=>b.scrollHeight>b.clientHeight));
    await body.focus(); await page.keyboard.press("End");
    await page.waitForFunction(()=>document.querySelector(".upd-modal .modal-body").scrollTop>0);
    await page.keyboard.press("Tab");
    assert.equal(await dialog.locator("#updSkip").evaluate(b=>b===document.activeElement),true);
    await page.click("#updGo");
    assert.equal(await page.isEnabled("#updLater"), false);
    assert.equal(await page.isEnabled("#updSkip"), false);
    assert.match(await page.textContent("#updGo"),/Скачиваю/);
    await page.evaluate(()=>openFirstRun());
    assert.equal(await page.locator(".fr-overlay.on").count(),0);
    await page.keyboard.press("Escape"); assert.ok(await dialog.isVisible());
    const progress = (got,total) => page.evaluate(([got,total]) => {
      devHandlers.update_progress.forEach(cb=>cb({got,total}));
    }, [got,total]);
    await progress(update.size / 4,0);
    assert.equal(await dialog.locator("progress").evaluate(p=>p.value),25);
    await progress(update.size + 100,update.size);
    assert.equal(await dialog.locator("progress").evaluate(p=>p.value),100);
    assert.ok(await layout());
    release();
    await page.locator("#updLine").filter({hasText:"Файл проверен"}).waitFor();
    await progress(1000,update.size);
    assert.match(await page.textContent("#updLine"),/Файл проверен/);
    applyRelease();
    await page.getByRole("alert").filter({hasText:"Установка отменена"}).waitFor();
    assert.equal(payload.size, update.size);
    assert.equal(payload.digest, update.digest);
    assert.ok(await page.isEnabled("#updGo"));
    assert.match(await page.textContent("#updGo"),/Повторить/);
    // Ошибка не запирает окно: повторная попытка действительно вызывает IPC ещё раз.
    const retry = page.waitForResponse("**/api/update_apply");
    await page.click("#updGo"); await retry;
    await page.getByRole("alert").filter({hasText:"Установка отменена"}).waitFor();
    assert.equal(downloads,2); assert.equal(installs,2);
    await page.click("#updLater");
    assert.match(await page.textContent("#sUpdState"), /последняя проверка/);
    await dialog.waitFor({state:"detached"});
    // На первом запуске таймер не перекрывает мастер даже во время переноса журнала.
    await page.setViewportSize({width:1250,height:850});
    await page.unroute("**/api/update_check");
    await api("set_settings",{settings:{updates:{mode:"weekly",skip:"2.4.0",last_check:0}}});
    await page.reload();
    let checks=0, releaseCheck;
    const pendingCheck = new Promise(resolve=>{releaseCheck=resolve;});
    await page.route("**/api/update_check",async route=>{
      checks++;
      if(checks===2) await pendingCheck;
      // Ядро запоминает дату до возврата ответа. Имитируем это для недельного режима.
      await api("set_settings",{settings:{updates:{last_check:update.last_check}}});
      await route.fulfill({json:update});
    });
    let finishMigration;
    const holdMigration=new Promise(resolve=>{finishMigration=resolve;});
    await page.route("**/api/journal_storage_switch",async route=>{
      await holdMigration;
      await route.fulfill({response:await route.fetch()});
    });
    try {
      await page.evaluate(()=>openFirstRun());
      const wizard=page.locator(".fr-overlay.on");
      await wizard.waitFor();
      await page.check('[name=frRoute][value=journal]');
      await page.click("#frOk");
      await page.check('[name=frV][value=off]');
      await page.click("#frOk");
      await page.check('[name=frStorage][value=sqlite]');
      await page.click("#frOk");
      const migration=page.waitForRequest("**/api/journal_storage_switch");
      await page.click("#frOk"); await migration;
      assert.ok(await page.isDisabled("#frOk"));
      await page.evaluate(()=>scheduleAutoUpdateCheck());
      await page.waitForFunction(()=>deferredUpdate!==null);
      assert.equal(checks,0);
      assert.equal(await dialog.count(),0);
      assert.equal(await page.locator(".fr-overlay.on").count(),1);
      finishMigration();
      await wizard.waitFor({state:"detached"});
      await dialog.waitFor();
      assert.equal(checks,1);
      assert.equal((await api("journal_storage_status")).backend,"sqlite");
      await page.evaluate(()=>openFirstRun());
      assert.equal(await page.locator(".fr-overlay.on").count(),0);
      await page.click("#updLater"); await dialog.waitFor({state:"detached"});
      // Ответ на уже начавшуюся проверку не теряем и не получаем заново после мастера.
      const asked=page.waitForRequest("**/api/update_check");
      await page.evaluate(()=>{checkUpdates(true);});
      await asked;
      await page.evaluate(()=>openFirstRun());
      await wizard.waitFor();
      releaseCheck();
      await page.waitForFunction(()=>deferredUpdate?.result?.available===true);
      assert.equal(await dialog.count(),0);
      await page.click("#frSkip");
      await wizard.waitFor({state:"detached"});
      await dialog.waitFor();
      assert.equal(checks,2);
      const prefs=(await api("state")).settings.updates;
      assert.equal(prefs.mode,"weekly");
      assert.equal(prefs.skip,"2.4.0");
      assert.equal(prefs.last_check,update.last_check);
      await page.click("#updLater"); await dialog.waitFor({state:"detached"});
    } finally { finishMigration();releaseCheck(); }
    assert.deepEqual(errors, []);
    console.log("OK: отдельные серверы, поздний и пустой ответ, контекст, Moodle /my/ и HTTP 503; обновление: разметка, фокус, размеры, прогресс, повтор после отказа и отложенное окно при первичной настройке.");
  } finally {
    release?.();
    await browser?.close();
    await close();
    fake.close();
    fs.rmSync(temp, {recursive:true, force:true});
  }
})().catch(e => { console.error(e); process.exitCode = 1; });
