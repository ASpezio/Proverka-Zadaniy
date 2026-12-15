"use strict";
const {spawn} = require("node:child_process");
const {once} = require("node:events");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

module.exports = function testServers() {
  const app = path.join(process.env.CARGO_TARGET_DIR || path.resolve("tools/devserver/target"),
    process.env.PV_BUILD || "release", process.platform === "win32" ? "devserver.exe" : "devserver");
  const children = [];
  async function server(data, program = app) {
    fs.mkdirSync(data, {recursive:true});
    const child = spawn(program, ["serve", "0", process.env.PV_UI_DIR || "ui"], {env:{...process.env, PROVERKA_DATA:data}, stdio:["ignore","ignore","pipe"]});
    children.push(child);
    const lines = require("node:readline").createInterface({input:child.stderr,crlfDelay:Infinity});
    let base, diagnostic="";
    for await (const line of lines) {
      diagnostic=(diagnostic+" "+line).slice(-2000);
      base=/http:\/\/127\.0\.0\.1:\d+/u.exec(line)?.[0];
      if (base) break;
    }
    assert.ok(base, diagnostic || "Стенд закрылся до запуска");
    const token = (await (await fetch(base+"/dev-session",{headers:{Origin:base,"X-Proverka-Client":"devserver"}})).json()).token;
    assert.ok(token);
    const api = async (method,payload={}) => {
      const r = await fetch(base+"/api/"+method,{method:"POST",
        headers:{Origin:base,"X-Proverka-Session":token,"Content-Type":"application/json"},body:JSON.stringify(payload)});
      const result = await r.json();
      if (!r.ok || result.error) throw new Error(result.error || r.statusText);
      return result;
    };
    return {base,api,stop:()=>stop(child)};
  }
  async function stop(child) {
    if (child.exitCode!==null || !child.pid || child.signalCode!==null) return;
    const wait = once(child,"exit"); child.kill(); await wait;
  }
  return {app,server, close:()=>Promise.all(children.map(stop))};
};
