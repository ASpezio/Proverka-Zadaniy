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

    const update = {available:true, current:"2.2.1", version:"2.2.2", last_check:1700000000,
      url:"https://github.com/example/test.exe", size:600000, digest:"sha256:fixture"};
    let payload;
    await page.route("**/api/update_check", route => route.fulfill({json:update}));
    const downloading = new Promise(resolve => { release = resolve; });
    await page.route("**/api/update_download", async route => {
      payload = route.request().postDataJSON();
      await downloading;
      await route.fulfill({json:{script:"mock"}});
    });
    await page.route("**/api/update_apply", route => route.fulfill({status:400, json:{error:"Установка отменена"}}));
    await page.click("#sUpdNow");
    await page.click("#updGo");
    assert.equal(await page.isEnabled("#updLater"), false);
    assert.equal(await page.isEnabled("#updSkip"), false);
    release();
    await page.locator("#updOut").filter({hasText:"Установка отменена"}).waitFor();
    assert.equal(payload.size, update.size);
    assert.equal(payload.digest, update.digest);
    assert.equal(await page.isEnabled("#updGo"), true);
    await page.click("#updLater");
    assert.match(await page.textContent("#sUpdState"), /последняя проверка/);
    assert.deepEqual(errors, []);
    console.log("OK: отдельные серверы, поздний и пустой ответ, контекст, Moodle /my/ и HTTP 503, отмена установки.");
  } finally {
    release?.();
    await browser?.close();
    await close();
    fake.close();
    fs.rmSync(temp, {recursive:true, force:true});
  }
})().catch(e => { console.error(e); process.exitCode = 1; });
