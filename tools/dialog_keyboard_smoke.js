// Проверка клавиатуры общих диалогов в реальном интерфейсе Chromium.
"use strict";
const assert = require("node:assert/strict");

module.exports = async function dialogKeyboardSmoke(browser, base) {
  const page = await browser.newPage({ viewport: {width:1100,height:700}, reducedMotion:"reduce" });
  page.setDefaultTimeout(9000);
  try {
    await page.goto(base);
    await page.locator("#app .page-head").waitFor();
    await page.evaluate(() => {
      document.querySelector("#setBtn").focus();
      const dlg = simpleModal("Проверка клавиатуры", '<button id="dialogTestAsk">Продолжить</button>');
      dlg.el.querySelector("#dialogTestAsk").onclick = async () => {
        dlg.el.dataset.answer = String(await askConfirm("Подтверждение внутри окна"));
      };
    });
    const overlay = page.locator(".modal-veil.on").filter({has:page.getByRole("heading",{name:"Проверка клавиатуры"})});
    const panel = overlay.locator("[role=dialog]");
    const focus = () => page.evaluate(() => document.activeElement?.outerHTML.split(">")[0]);
    await overlay.waitFor();
    assert.equal(await panel.locator('[data-close]').evaluate(el => el===document.activeElement),true,`Не перенесён фокус: ${await focus()}`);
    assert.equal(await panel.getAttribute("aria-label") || await panel.evaluate(el => document.getElementById(el.getAttribute("aria-labelledby"))?.textContent),"Проверка клавиатуры");
    await page.keyboard.press("Shift+Tab");
    assert.match(await focus(),/id="dialogTestAsk"/);
    await page.keyboard.press("Tab");
    assert.match(await focus(),/data-close/u);
    await page.keyboard.press("Tab");
    await page.keyboard.press("Enter");
    const ask = page.getByRole("alertdialog",{ name:"Подтвердите" });
    await ask.waitFor();
    await page.keyboard.press("Escape");
    await ask.waitFor({state:"detached"});
    assert.equal(await overlay.getAttribute("data-answer"),"false");
    assert.match(await focus(),/id="dialogTestAsk"/);
    await page.keyboard.press("Escape");
    await panel.waitFor({state:"detached"});
    assert.match(await focus(),/id="setBtn"/);

    // Даже если Tab уже увёл фокус с поля, Escape отменяет диалог ввода.
    await page.evaluate(() => { window.testText = askText("Тест поля","пример"); });
    let textDialog=page.getByRole("dialog",{name:"Тест поля"});
    await textDialog.waitFor();
    await page.keyboard.press("Tab");
    await page.keyboard.press("Escape");
    await textDialog.waitFor({state:"detached"});
    assert.equal(await page.evaluate(()=>window.testText),null);
    assert.match(await focus(),/id="setBtn"/);
    await page.evaluate(() => { window.testDeadline = askDeadline(0); });
    const dateDialog=page.getByRole("dialog",{name:"Срок сдачи"});
    await dateDialog.waitFor();
    assert.match(await focus(),/id="dlIn"/);
    await page.keyboard.press("Escape");
    await dateDialog.waitFor({state:"detached"});
    assert.equal(await page.evaluate(()=>window.testDeadline),null);
    assert.match(await focus(),/id="setBtn"/);
    console.log("OK: фокус внутри диалогов, Escape только для верхнего окна, фокус возвращается.");
  } finally { await page.close(); }
};
