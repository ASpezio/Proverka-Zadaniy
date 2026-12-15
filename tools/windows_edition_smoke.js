// Проверяем, что в готовый Windows EXE действительно попал нужный интерфейс.
// Временный профиль WebView2 и локальный тестовый порт только для процесса
// из dist, только в одноразовой Windows GitHub. Никаких данных преподавателя.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const net = require("node:net");
const { spawn } = require("node:child_process");
const { once } = require("node:events");
const { setTimeout: delay } = require("node:timers/promises");

const probe = `(() => ({
  mode: document.body?.dataset.appMode,
  steps: Array.from(document.querySelectorAll("#steps .step[data-view]"), el => el.dataset.view),
  header: !!document.querySelector("#view .page-head"),
  journal: !!document.querySelector("#view #jNewGroup") && !!document.querySelector("#view #jImp"),
  checking: !!document.querySelector("#view #photoTaskBtn") && !!document.querySelector("#view #addTaskSemester")
}))()`;

async function testPort() {
  const local = net.createServer();
  local.listen(0, "127.0.0.1");
  await once(local, "listening");
  const port = local.address().port;
  await new Promise(resolve => local.close(resolve));
  return port;
}

async function documentState(port) {
  const base = "127.0.0.1:" + port;
  const response = await fetch("http://" + base + "/json/list", { redirect: "error", signal: AbortSignal.timeout(2000) });
  const targets = await response.json();
  const view = targets.find(t => ["page", "webview"].includes(t.type) && /^(?:https?:\/\/tauri\.localhost|tauri:\/\/localhost)\//.test(t.url));
  if (!view) throw Error("Нет страницы приложения в WebView2");
  const socket = new URL(view.webSocketDebuggerUrl);
  assert.ok(socket.protocol === "ws:" && ["localhost", "127.0.0.1"].includes(socket.hostname) &&
    socket.port === String(port) && socket.pathname.startsWith("/devtools/page/"));
  socket.hostname = "127.0.0.1";
  const ws = new WebSocket(socket);
  try {
    return await new Promise((resolve, reject) => {
      const timer = AbortSignal.timeout(3000);
      timer.onabort = () => reject(Error("WebView2 не ответил"));
      ws.onopen = () => ws.send(JSON.stringify({ id: 1, method: "Runtime.evaluate", params: { expression: probe, returnByValue: true } }));
      ws.onerror = () => reject(Error("Нет подключения к окну WebView2"));
      ws.onmessage = event => {
        const response = JSON.parse(event.data);
        if (response.id === 1) resolve(response.result?.result?.value);
      };
    });
  } finally { ws.close(); }
}

async function boot(mode, filename) {
  const temp = fs.mkdtempSync(path.join(process.env.RUNNER_TEMP, "pv-" + mode + "-"));
  const dir = path.join(temp, "Данные"), exe = path.join(temp, "Проверка заданий.exe");
  fs.copyFileSync(path.resolve("dist", filename), exe);
  fs.mkdirSync(dir);
  fs.writeFileSync(path.join(temp, "portable.txt"), "");
  fs.writeFileSync(path.join(dir, "settings.json"), JSON.stringify({
    onboarded: true, updates: { mode: "manual" }, sound: false, animations: false
  }));
  const port = await testPort();
  const env = { ...process.env };
  for (const key of ["SIGN_PFX_BASE64", "SIGN_PFX_PASSWORD", "GH_TOKEN", "GITHUB_TOKEN"]) delete env[key];
  const child = spawn(exe, [], { cwd: temp, stdio: "ignore", env: {
    ...env, WEBVIEW2_USER_DATA_FOLDER: path.join(temp, "browser"),
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-address=127.0.0.1 --remote-debugging-port=" + port
  }});
  await once(child, "spawn");
  try {
    const end = Date.now() + 60000;
    let status = "Нет ответа";
    do {
      await delay(350);
      if (child.exitCode !== null) throw Error(filename + " завершился раньше времени: " + child.exitCode);
      let view;
      try { view = await documentState(port); } catch (e) { status = e.message; continue; }
      status = JSON.stringify(view);
      if (!view?.header || !(view.journal || view.checking)) continue;
      assert.equal(view.mode, mode, filename);
      assert.equal(view.journal, mode === "journal", filename);
      assert.equal(view.checking, mode === "checking", filename);
      assert.equal(view.steps.includes("journal"), mode === "journal", filename);
      assert.equal(view.steps.includes("check"), mode === "checking", filename);
      console.log(filename, status);
      return;
    } while (Date.now() < end);
    throw Error(filename + " не открыл нужный экран: " + status);
  } finally {
    if (child.exitCode === null) {
      const exited = once(child, "exit");
      child.kill();
      await exited;
    }
  }
}

module.exports = probe;
if (require.main === module) (async () => {
  const env = process.env;
  if (process.platform !== "win32" || env.RUNNER_ENVIRONMENT !== "github-hosted" ||
      env.GITHUB_ACTIONS !== "true" || !env.RUNNER_TEMP || !env.CI) {
    throw Error("Только для изолированной Windows в GitHub Actions");
  }
  await boot("journal", "Proverka-Journal.exe");
  await boot("checking", "Proverka-Checking.exe");
})().catch(error => { console.error(error); process.exitCode = 1; });
