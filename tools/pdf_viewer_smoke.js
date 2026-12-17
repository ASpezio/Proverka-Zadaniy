// Проверка реального PDF из списка работ: импорт, просмотр и выход без перезапуска.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

function onePagePdf() {
  const stream = "BT /F1 14 Tf 50 650 Td (Synthetic PDF) Tj ET\n";
  const objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>",
    `<< /Length ${stream.length} >>\nstream\n${stream}endstream`,
    "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
  ];
  let pdf = "%PDF-1.4\n";
  const offsets = objects.map((obj, i) => {
    const off = pdf.length;
    pdf += `${i+1} 0 obj\n${obj}\nendobj\n`;
    return off;
  });
  const xref = pdf.length;
  return pdf + `xref\n0 6\n0000000000 65535 f \n${offsets.map(off=>String(off).padStart(10,"0")+" 00000 n \n").join("")}trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
}

module.exports = async function pdfViewerSmoke(browser, base) {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(),"pv-pdf-viewer-"));
  const file = path.join(folder,"Пример PDF.pdf");
  fs.writeFileSync(file,onePagePdf());
  const page = await browser.newPage({viewport:{width:520,height:700},reducedMotion:"reduce"});
  const errors = [];
  page.on("pageerror", e => errors.push(e.message));
  page.setDefaultTimeout(9000);
  let id;
  try {
    await page.goto(base);
    await page.locator("#app .page-head").waitFor();
    id = await page.evaluate(async path => {
      S.state = await api("add_paths",{kind:"works",paths:[path],group:"Проба",free_check:true});
      return S.state.added_ids[0];
    },file);
    assert.ok(id);
    await page.click('[data-view="works"]');
    const opener = page.locator(`tr[data-id="${id}"] [data-view-doc]`);
    const modal = page.getByRole("dialog",{name:"Пример PDF.pdf"});
    const close = modal.getByRole("button",{name:"Закрыть документ"});
    const renderedPage = modal.locator(".dv-pdfpage");
    await opener.click();
    await renderedPage.waitFor();
    await close.click();
    await modal.waitFor({state:"detached"});
    assert.equal(await opener.evaluate(el=>el === document.activeElement),true);

    await opener.click();
    await renderedPage.waitFor();
    await modal.locator("#dvPdfText").click();
    const text = page.getByRole("dialog",{name:"Текст PDF"});
    await text.waitFor();
    assert.match(await text.locator("textarea").inputValue(),/Synthetic PDF/);
    await page.keyboard.press("Escape");
    await text.waitFor({state:"detached"});
    assert.equal(await modal.count(),1,"Escape из текста не должен закрывать просмотр");
    await page.keyboard.press("Escape");
    await modal.waitFor({state:"detached"});

    // Сохранённый поворот виден сразу: не переиспользуем уже открытый старый PDF.
    await opener.click();
    await renderedPage.waitFor();
    await modal.locator("#dvEdit").click();
    await modal.locator("[data-prot]").click();
    await page.waitForFunction(() => {
      const canvas = document.querySelector(".dv-pdfpage");
      return canvas?.width > canvas?.height;
    });
    await modal.locator("#dvSave").click();
    await page.locator('.ask-veil.on [data-a="1"]').click();
    await page.waitForFunction(() => {
      const view = document.querySelector(".dv-modal");
      const canvas = view?.querySelector(".dv-pdfpage");
      return view?.querySelector("#dvSave")?.disabled && canvas?.width > canvas?.height;
    });
    await close.click();
    await modal.waitFor({state:"detached"});

    // Выйти можно до получения ответа ядра; поздний ответ окно не открывает.
    let send;
    const pending = new Promise(resolve=>{ send=resolve; });
    let sent;
    const responseSent = new Promise(resolve=>{ sent=resolve; });
    await page.route("**/api/doc_view",async route=>{
      const response = await route.fetch();
      await pending;
      try { await route.fulfill({response}); } finally { sent(); }
    },{times:1});
    try {
      await opener.click();
      await modal.getByText("Открываю документ…").waitFor();
      await page.keyboard.press("Escape");
      await modal.waitFor({state:"detached"});
    } finally { send(); }
    await responseSent;
    assert.equal(await modal.count(),0);
    assert.deepEqual(errors,[]);
    console.log("OK: PDF из списка работ закрывается крестиком, Escape и во время загрузки.");
  } finally {
    if (id) await page.evaluate(async id=>{await api("remove",{kind:"works",id});},id).catch(()=>{});
    await page.close();
    fs.rmSync(folder,{recursive:true,force:true});
  }
};
