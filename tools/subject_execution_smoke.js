"use strict";
// Real settings drawer, real devserver denial. The second page only simulates
// native Windows policy persistence; actual Windows isolation has its own CI job.
const assert = require("node:assert/strict");
const fs = require("node:fs"), os = require("node:os"), path = require("node:path");
const { chromium } = require("playwright");
const servers = require("./audit_smoke_server")();

(async () => {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), "pv-student-execution-"));
  let browser;
  try {
    const { api, base } = await servers.server(temp);
    await api("set_settings", { settings: { onboarded: true } });
    const status = await api("subject_status");
    assert.equal(status.student_supported, false);
    await assert.rejects(api("subject_execution_policy", { enabled: true }));
    browser = await chromium.launch();
    const errors = [];
    async function settings(page) {
      page.on("pageerror", e => errors.push(e.message));
      await page.goto(base);
      await page.locator("#setBtn").click();
      const toggle = page.locator("#subStudentExecution");
      await toggle.waitFor({state:"attached"});
      return toggle;
    }
    const page = await browser.newPage();
    assert.equal(await (await settings(page)).isDisabled(), true);
    await page.close();

    const native = await browser.newPage();
    let allowed = false;
    await native.route("**/api/subject_status", route => route.fulfill({ json: {
      ...status, installed: true, supported: true, student_supported: true, student_enabled: allowed
    } }));
    await native.route("**/api/subject_execution_policy", route => {
      const body = route.request().postDataJSON(); assert.equal(typeof body.enabled, "boolean");
      allowed = body.enabled;
      return route.fulfill({ json: { student_enabled: allowed } });
    });
    let toggle = await settings(native);
    assert.equal(await toggle.isChecked(), false);
    await toggle.check();
    await native.waitForFunction(() => !document.querySelector("#subStudentExecution").disabled);
    assert.equal(allowed, true);
    await native.locator("#drawerClose").click();
    await native.locator("#setBtn").click();
    toggle = native.locator("#subStudentExecution");
    await toggle.waitFor({state:"attached"});
    assert.equal(await toggle.isChecked(), true);
    await toggle.uncheck();
    await native.waitForFunction(() => !document.querySelector("#subStudentExecution").disabled);
    assert.equal(allowed, false);
    assert.deepEqual(errors, []);
    console.log("OK: student execution defaults off, devserver rejects it; native UI opt-in and revoke round-trip.");
  } finally {
    if (browser) await browser.close();
    await servers.close();
    fs.rmSync(temp,{recursive:true,force:true});
  }
})().catch(err => { console.error(err); process.exitCode = 1; });
