// Синтетическая работа: без Office, доступа к модели или файлов преподавателя.
// Запуск из ui_smoke.js с локальным devserver.
const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");
const {PDFDocument} = require("../ui/vendor/pdf-lib.min.js");

module.exports = async function checkAccessAndRpd(page) {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), "pv-rpd-access-"));
  const file = name => path.join(temp, name);
  const pick = async (selector, name) => {
    page.once("dialog", dialog => dialog.accept(file(name)));
    await page.click(selector);
  };
  let id;
  try {
    fs.writeFileSync(file("Учебная.accdb"), require("./access_fixture")());
    fs.writeFileSync(file("Макет.txt"), "\ufeff"+[
      "Version =20", "Begin Form", "Begin", "Begin Section", 'Name ="Область данных"', "Begin",
      "Begin TextBox", "Left =1500", "Top =300", "Width =2100", "Height =330",
      'ControlSource ="Цена"', "Begin", "Begin Label", 'Caption ="<b>Цена</b>"', "End", "End", "End",
      "Begin CommandButton", "Top =900", 'Caption ="Провести"', 'OnClick ="[Event Procedure]"',
      "End", "End", "End", "End", "End", "CodeBehindForm", 'Caption ="Не показывать"'
    ].join("\r\n"), "utf16le");
    const pdf = await PDFDocument.create();
    for (const n of [1,2]) pdf.addPage([230,360]).drawText("Page " + n, {x:20,y:290});
    fs.writeFileSync(file("Отчёт.pdf"), await pdf.save());
    fs.writeFileSync(file("Результаты.txt"), "Планируемые результаты обучения\nЛ1. Оценивать качество данных\nМ2. Анализировать информацию.\nП 10. Строить диаграммы.\n3.1. Структура дисциплины\nП11. Чужой результат");
    id = await page.evaluate(async path => {
      S.state = await api("add_paths", {kind:"works",paths:[path],group:"СПО-9",free_check:true});
      const [id] = S.state.added_ids;
      if (!id) throw Error("База не добавлена в работы");
      await openWork(id);
      return id;
    }, file("Учебная.accdb"));
    await page.click("#viewFile");
    await page.click('[data-db-tab="3"]');
    const direct = async title => {
      await page.locator("[data-db-names] button").filter({hasText:"Заказы"}).click();
      await page.locator(".db-object-title").filter({hasText:title}).waitFor();
      if (await page.locator(".db-sheet button, .db-sheet b, .db-sheet [onclick]").count() ||
          await page.isVisible("[data-db-file]")) throw Error("Нельзя исполнять элементы Access или требовать файл");
    };
    await direct("Приём заказа");
    if (await page.innerText(".db-Label") !== "<b>Итого</b>" ||
        await page.innerText(".db-CommandButton") !== "Принять" ||
        await page.innerText(".db-TextBox") !== "Сумма" ||
        await page.locator(".db-TextBox").evaluate(el=>el.style.left) !== "100px") {
      throw Error("Не прочитаны элементы формы из базы");
    }
    await page.click(".db-fallback summary");
    await pick("[data-db-file]", "Макет.txt");
    await page.locator(".db-TextBox").filter({hasText:"Цена"}).waitFor();
    if (await page.locator(".db-control").count() !== 3 ||
        await page.locator(".db-layout b, .db-layout button").count() ||
        await page.innerText(".db-Label") !== "<b>Цена</b>" ||
        await page.locator(".db-TextBox").evaluate(el => el.style.left) !== "100px") {
      throw Error("Ошибка статического просмотра поля или подписи формы");
    }
    await page.click('[data-db-tab="4"]');
    await direct("Итог за месяц");
    if (await page.innerText(".db-report .db-Label") !== "Оборот") throw Error("Перепутаны одноимённые форма и отчёт");
    await page.click(".db-fallback summary");
    await pick("[data-db-file]", "Отчёт.pdf");
    await page.locator('.db-page canvas[aria-label="Страница 1"]').waitFor();
    await page.click("[data-next]");
    await page.locator('.db-page canvas[aria-label="Страница 2"]').waitFor();
    if (!await page.isDisabled("[data-next]")) throw Error("Конец PDF не распознан");
    await page.click("[data-prev]");
    await page.locator('.db-page canvas[aria-label="Страница 1"]').waitFor();
    await page.click("#dvClose");
    await page.locator("#dvClose").waitFor({state:"detached"});
    await page.evaluate(() => { closeDrawer(); openLearning("", "Результаты СПО-9"); });
    await pick("#leFile","Результаты.txt");
    await page.locator("#leStatus").filter({hasText:"без отправки модели"}).waitFor();
    const codes = await page.locator('#leRows [data-k="code"]').evaluateAll(els=>els.map(el=>el.value));
    if (codes.join("|") !== "Л1|М2|П10") throw Error("Неверные коды РПД: " + codes);
    await page.keyboard.press("Escape");
    await page.locator("#leSave").waitFor({state:"detached"});
  } finally {
    if (id) await page.evaluate(async id=>{S.state = await api("remove", {kind:"works",id});},id);
    fs.rmSync(temp,{recursive:true,force:true});
  }
};
