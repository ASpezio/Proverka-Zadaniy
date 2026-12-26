// Из корня: cargo build --release --manifest-path tools/devserver/Cargo.toml
// node tools/check_safety_smoke.js (Playwright, Chromium). Только временная папка,
// вымышленные ответы и собственный тестовый сервер; ни одной отправки в облако.
"use strict";
const { chromium } = require("playwright");
const { spawn } = require("node:child_process");
const fs = require("node:fs");
const http = require("node:http");
const os = require("node:os");
const path = require("node:path");
const assert = require("node:assert/strict");
const { once } = require("node:events");
const { setTimeout: delay } = require("node:timers/promises");

(async () => {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(),"pv-safety-"));
  const app = path.resolve("tools/devserver/target/release/devserver") + (process.platform === "win32" ? ".exe" : "");
  const calls = [];
  const server = http.createServer(async (req,res) => {
    if (req.method !== "POST") return res.end('{"data":[]}');
    let body = "";
    for await (const chunk of req) body += chunk;
    calls.push(body);
    if (calls.length === 2) return; // Обрываем приложение во время второго ответа.
    res.setHeader("Content-Type","application/json");
    res.end(JSON.stringify({ choices:[{message:{content:JSON.stringify({grade:4,summary:"Ответ проверен"})}}] }));
  });
  let child, browser;
  async function stop() {
    if (!child || child.exitCode !== null || child.signalCode !== null) return;
    const exited = once(child,"exit");
    child.kill("SIGKILL");
    await exited;
  }
  async function start() {
    child = spawn(app,["serve","0","ui"], { env:{...process.env, PROVERKA_DATA:temp}, stdio:["ignore","ignore","pipe"] });
    // stderr is a stream: the address may span multiple chunks.
    const base = await new Promise((resolve, reject) => {
      const current = child;
      let output = "";
      const finish = (err, url) => {
        clearTimeout(timeout);
        current.stderr.off("data", data);
        current.off("error", failure);
        current.off("exit", exit);
        if (err) reject(err); else resolve(url);
      };
      const failure = err => finish(err);
      const exit = (code, signal) => finish(new Error(`devserver exited (${code ?? signal}): ${output}`));
      const data = chunk => {
        output = (output + chunk.toString()).slice(-8192);
        // Wait for a delimiter, otherwise a port split across chunks is truncated.
        const url = /http:\/\/127\.0\.0\.1:\d+(?=[ \t\r\n])/.exec(output)?.[0];
        if (url) finish(null, url);
      };
      const timeout = setTimeout(() => finish(new Error(`devserver startup timed out: ${output}`)), 15000);
      current.once("error", failure);
      current.once("exit", exit);
      current.stderr.on("data", data);
    });
    const headers = {"X-Proverka-Client":"devserver",Origin:base};
    const token = (await (await fetch(base+"/dev-session",{headers})).json()).token;
    const api = async (method,payload={}) => {
      const r = await fetch(base+"/api/"+method,{ method:"POST", headers:{Origin:base,"X-Proverka-Session":token,"Content-Type":"application/json"}, body:JSON.stringify(payload) });
      const json = await r.json();
      assert.ok(r.ok,json.error);
      return json;
    };
    return {base,api};
  }

  try {
    server.listen(0,"127.0.0.1");
    await once(server,"listening");
    browser = await chromium.launch(process.env.PV_CHROMIUM ? {executablePath:process.env.PV_CHROMIUM} : {});
    let {base,api} = await start();
    const providers = [
      {id:"local",kind:"openai",name:"Basalt",model:"local-qa",base_url:"http://127.0.0.1:"+server.address().port+"/v1",retries:0},
      {id:"ext",kind:"openai",name:"Пример",model:"review-qa",base_url:"https://example.invalid/v1"}
    ];
    await api("set_settings",{settings:{onboarded:true, updates:{mode:"manual"}, providers, active_provider:"local", concurrency:1,
      cache_results:false, reuse_copies:false, journal_auto:true, double_check:{enabled:true,provider:"ext",when:"disputed"}}});
    const names = ["Иванов","Петров","Николаев"];
    const paths = names.map((n,i) => {
      const f = path.join(temp,n+".txt");
      fs.writeFileSync(f,"Материал номер "+(i+1)+". Учебный ответ.");
      return f;
    });
    const added = await api("add_paths",{kind:"works",paths,group:"Учебная",free_check:true});
    assert.equal(added.added_ids.length,3);
    const errors = [];
    async function openCheck() {
      const page = await browser.newPage({ viewport:{width:1060,height:690},reducedMotion:"reduce" });
      page.on("pageerror", e => errors.push(e.message));
      page.setDefaultTimeout(9000);
      await page.goto(base);
      await page.click('[data-view="check"]');
      await page.waitForSelector(".safety-strip[data-proof]");
      return page;
    }
    let page = await openCheck();
    assert.match(await page.textContent(".safety-strip"),/Локально и в облаке/);
    let reached, release;
    const requested = new Promise(resolve => { reached = resolve; });
    const waiting = new Promise(resolve => { release = resolve; });
    let preflights = 0;
    const intercept = async route => {
      preflights++;
      reached();
      await waiting;
      await route.continue();
    };
    await page.route("**/api/state", intercept);
    await page.click("#runBtn");
    await requested;
    assert.equal(await page.locator("#runBtn").isDisabled(), true);
    await page.locator("#actionStatus.show").waitFor();
    assert.match(await page.textContent("#actionStatus.show"), /Подготавливаю работы/);
    await page.evaluate(() => startCheck(null)); // запуск из другого места тоже не обходит блокировку
    assert.equal(preflights,1);
    release();
    await page.unroute("**/api/state", intercept);
    const detail = await page.textContent(".safety-details");
    assert.match(detail,/example\.invalid/);
    assert.match(detail,/Перепроверка только спорных/);
    assert.match(detail,/Иванов\.txt/);
    assert.equal(await page.locator("#actionStatus.show").count(),0);
    await page.click("[data-safety-cancel]");
    await page.waitForFunction(() => !document.querySelector("#runBtn")?.disabled);
    assert.equal(await page.locator("#actionStatus.show").count(),0);
    assert.equal(calls.length,0);
    assert.equal((await api("state")).running,false);

    await page.route("**/api/state", route => route.fulfill({ status:503, json:{error:"Тестовый сбой подготовки"} }), {times:1});
    await page.click("#runBtn");
    await page.locator(".toast.err").filter({hasText:"Тестовый сбой подготовки"}).waitFor();
    assert.equal(await page.locator("#actionStatus.show").count(),0);
    assert.equal(await page.locator("#runBtn").isDisabled(), false);
    await page.close();

    await api("set_settings",{settings:{double_check:{enabled:false}}});
    page = await openCheck();
    assert.match(await page.textContent(".safety-strip"),/На этом компьютере/);
    await page.click("#runBtn");
    for(let i=0;i<100&&calls.length<2;i++) await delay(80);
    assert.equal(calls.length,2);
    await stop();
    await page.close();
    ({base,api} = await start());
    page = await openCheck();
    assert.match(await page.textContent(".paused-box"),/Уже готовы: 1\. Осталось: 2/);
    assert.equal(calls.length,2);
    await page.click("#runResume");
    await page.waitForFunction(() => !S.run.running && works().filter(w=>w.outcome.status==="done").length===3);
    assert.equal(calls.length,4);
    assert.ok(!calls.slice(1).some(call=>call.includes(/Материал номер \d+/.exec(calls[0])[0])));
    assert.equal((await api("state")).checkpoint,null);
    assert.deepEqual(errors,[]);
    console.log("OK: immediate loading, duplicate guard, cancel and error recovery, one-click local, forced restart, 1 saved + 2 resumed");
  } finally {
    await browser?.close();
    await stop();
    server.closeAllConnections();
    server.close();
    fs.rmSync(temp,{recursive:true,force:true});
  }
})().catch(e=>{ console.error(e); process.exitCode = 1; });
