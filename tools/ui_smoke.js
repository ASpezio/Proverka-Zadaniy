// Проверка интерфейса без Windows: devserver + Chromium (Playwright).
// Открывает все шаги, журнал, настройки, окна Moodle и архива и падает,
// если в странице случилась ошибка JavaScript или что-то не отрисовалось.
//
//   node tools/ui_smoke.js http://127.0.0.1:8790 [папка-для-скриншотов]
//
// Данные — только вымышленные студенты (создаются через API).
const { chromium } = require("playwright");

const base = process.argv[2] || "http://127.0.0.1:8790";
const shots = process.argv[3] || "";

let token;
async function checkLookAndMotion(browser) {
  // Отдельное окно и локальные ответы на запись настроек: остальные проверки
  // увидят исходную тему, даже если этот сценарий прервётся на середине.
  const page = await browser.newPage({ reducedMotion: "reduce", viewport: { width: 1100, height: 680 } });
  const errors = [];
  page.on("pageerror", e => errors.push(e.message));
  page.setDefaultTimeout(8000);
  let prefs;
  await page.route("**/api/state", async route => {
    const response = await route.fetch();
    const state = await response.json();
    prefs ??= { ...state.settings, look_style: "notebook", theme: "paper", animations: true, perf: { effects: true } };
    await route.fulfill({ response, json: { ...state, settings: prefs } });
  });
  await page.route("**/api/set_settings", route => {
    Object.assign(prefs, route.request().postDataJSON().settings);
    return route.fulfill({ json: prefs });
  });
  await page.goto(base);
  await page.locator('#app[data-style="notebook"] .page-head').waitFor();
  // Смотрим итоговый пиксель, не только CSS: любой сплошной предок листа
  // (например, body или .app) превратил бы его в непрозрачный.
  async function checkAlpha(mode, expected) {
    const r = await page.locator("#sheet").boundingBox();
    const clip = { x: Math.floor(r.x + r.width - 13), y: Math.floor(r.y + r.height * .7), width: 2, height: 2 };
    const png = await page.screenshot({ omitBackground: true, clip });
    const alpha = await page.evaluate(async src => {
      const img = new Image();
      img.src = src;
      await img.decode();
      const ctx = document.createElement("canvas").getContext("2d");
      ctx.drawImage(img, 0, 0);
      return ctx.getImageData(0, 0, 1, 1).data[3];
    }, "data:image/png;base64," + png.toString("base64"));
    if (Math.abs(alpha - expected) > 2) throw Error(mode + ": альфа листа " + alpha + ", ожидалось " + expected);
  }
  await checkAlpha("Классическая тема", 255);
  await page.click("#lookBtn");
  const matte = page.locator('[data-cs="blur"]');
  await page.click("#lkNewStyle");
  for (const n of [0, 1, 50, 100]) {
    const radius = await matte.evaluate((el, value) => {
      el.value = value;
      el.dispatchEvent(new Event("input", { bubbles: true }));
      if (Number($("#csGv").textContent) !== value) throw Error("Нет шага в 1 % у матового стекла");
      return Number(getComputedStyle($("#sheet")).backdropFilter.match(/blur\(([\d.]+)px\)/)?.[1]);
    }, n);
    if (radius !== n * .24) throw Error("Радиус матового стекла при " + n + " %: " + radius);
  }
  await page.click("#csNo");
  await page.locator("#csNo").waitFor({ state: "detached" });
  await page.click('[data-st="liquid"]');
  await page.waitForFunction(() => settings().look_style === "liquid");
  const glass = page.locator("#lkGlassValue");
  await glass.waitFor();
  if (!await page.locator(".look-modal").evaluate(el => getComputedStyle(el).backdropFilter.includes("blur")))
    throw Error("Окно оформления не размывает находящиеся под ним элементы");
  for (const n of [0, 1, 15, 30]) {
    const radius = await glass.evaluate((el, value) => {
      el.value = value;
      el.dispatchEvent(new Event("input", { bubbles: true }));
      return Number(getComputedStyle($(".look-modal")).backdropFilter.match(/blur\(([\d.]+)px\)/)?.[1]);
    }, n);
    if (radius !== n * .8) throw Error("Размытие диалога при " + n + " %: " + radius);
  }
  await glass.press("Home");
  await page.waitForFunction(() => settings().ui?.glass_percent === 0 && !document.documentElement.hasAttribute("data-glass"));
  await glass.press("End");
  await page.waitForFunction(() => settings().ui?.glass_percent === 30);
  await page.reload();
  await page.locator('#app[data-style="liquid"] .page-head').waitFor();
  await checkAlpha("Liquid Glass после перезапуска, 30 %", 179);
  for (const n of [0, 1, 15, 24, 30]) {
    await page.evaluate(value => syncGlass(value), n);
    await checkAlpha("Liquid Glass " + n + " %", Math.round(255 * (100 - n) / 100));
  }
  await page.emulateMedia({ forcedColors: "active", reducedMotion: "reduce" });
  await page.waitForFunction(() => !document.documentElement.hasAttribute("data-glass"));
  await checkAlpha("Контрастная тема Windows", 255);
  await page.emulateMedia({ forcedColors: "none", reducedMotion: "reduce" });
  await page.waitForFunction(() => document.documentElement.hasAttribute("data-glass"));
  await page.evaluate(() => {
    if (!reducedMotion() || getComputedStyle($("#drawer")).transitionDuration !== "0s")
      throw Error("Анимации окна не отключились вместе с Windows");
    const probe = document.createElement("div");
    probe.innerHTML = gradeSvg(4.5, "motion") + '<div class="work-text"><mark class="flash">Факт</mark></div><b></b>';
    $("#app").appendChild(probe);
    const style = sel => getComputedStyle(probe.querySelector(sel));
    if (style(".digit").strokeDashoffset !== "0px" || style(".half").opacity !== "1")
      throw Error("Без анимации не видна дробная оценка");
    if (style("mark").animationName !== "none" || style("mark").outlineStyle !== "solid")
      throw Error("Вместо неподвижной рамки замечания включена анимация");
    countUp(probe.querySelector("b"), 99, 900);
    if (probe.querySelector("b").textContent !== "99") throw Error("Счётчик не показал итог мгновенно");
    probe.remove();
  });
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await page.waitForFunction(() => !reducedMotion());
  await page.evaluate(() => {
    const readGlass = () => parseFloat(getComputedStyle(document.body).getPropertyValue("--glass-clear"));
    for (const n of [0, 1, 0, 30]) {
      const was = readGlass();
      syncGlass(n);
      const anim = document.body.getAnimations().find(x => x.transitionProperty === "--glass-clear");
      if (!anim) throw Error("Нет плавного перехода " + was + " → " + n);
      anim.pause();
      anim.currentTime = anim.effect.getTiming().duration / 2;
      const middle = readGlass();
      if (!(middle > Math.min(was, n) && middle < Math.max(was, n))) throw Error("Нет промежуточного кадра при смене прозрачности");
      anim.finish();
    }
    applyPerfUi({ animations: false, perf: { effects: false } });
    if (!reducedMotion() || getComputedStyle($(".page-head")).backdropFilter !== "none")
      throw Error("Не отключились эффекты и анимации в настройках приложения");
  });
  await checkAlpha("Эффекты отключены", 255);
  await page.close();
  if (errors.length) throw Error("Оформление: " + errors.join("; "));
}

async function checkTeachingEditors(page) {
  // При открытии окно сдвигается. Дождёмся конца перехода до первого клика.
  const waitForModal = () => page.locator(".modal-veil.on .modal").last()
    .evaluate(async el => { await Promise.allSettled(el.getAnimations().map(anim => anim.finished)); });
  await page.evaluate(() => {
    const row = normalizeEntry({ code: undefined, kind: 2, description: null });
    if (row.code || row.title || row.description || row.kind !== "2") throw Error("Нормализация полей");
    const path = "C:\\Мой сервер\\tool.py";
    const expected = JSON.stringify([path, "--stdio", ""]);
    if (JSON.stringify(parseMcpArgs(`"${path}" --stdio ""`)) !== expected ||
        JSON.stringify(parseMcpArgs(expected)) !== expected) throw Error("Аргументы MCP");
    openLearning("", "Тестовый предмет");
  });
  await page.locator("#leRows").filter({hasText:"вручную"}).waitFor();
  await waitForModal();
  await page.click("#leAdd");
  await page.locator('#leRows [data-k="code"]').waitFor();
  await page.click("#leSave");
  await page.locator("#leStatus").filter({hasText:"Укажите код"}).waitFor();
  await page.fill('#leRows [data-k="code"]', "П1");
  await page.fill('#leRows [data-k="description"]', "Читает диаграммы");
  await page.click("#leEdit");
  await page.locator("#leRows").filter({hasText:"Читает диаграммы"}).waitFor();
  await page.click("#leRows [data-drop]");
  await page.locator("#leRows").filter({hasText:"вручную"}).waitFor();
  await page.keyboard.press("Escape");
  await page.locator("#leSave").waitFor({state:"detached"});

  await page.evaluate(() => editLocalServers());
  await waitForModal();
  await page.click("#mcTemplate");
  await page.click('[data-template="Python"]');
  const draft = page.locator("#mcList .edu-entry").last();
  if (!(await draft.locator("[data-cmd]").inputValue()).endsWith(".py")) throw Error("Шаблон Python");
  await draft.locator("[data-browse]").waitFor();
  await draft.locator("[data-probe]").waitFor();
  await page.keyboard.press("Escape");
  await page.locator("#mcSave").waitFor({state:"detached"});
}

async function checkTeaching(page) {
  const pattern = "**/api/doc_view";
  await page.route(pattern, route=>route.fulfill({json:{
    kind:"access",editable:false,driver:"ODBC",forms:["<b>Карточка</b>"],reports:["Оборот"],
    tables:[{name:"Заказы",fields:[{name:"Код",type:"LONG"}],rows:[[42]]}],
    relations:[{from:"Заказы.Код",to:"Строки.Заказ",type:"1:N",integrity:true}],
    queries:[{name:"Сумма",sql:"SELECT '<b>данные</b>' FROM [Заказы]"}]
  }}));
  try {
    await page.evaluate(()=>openDocView("База.accdb"));
    await page.locator("#dbTable").waitFor();
    if(await page.innerText(".edu-panel td")!=="42")throw Error("Нет строк Access");
    await page.click('[data-db-tab="1"]');
    await page.getByText("Строки.Заказ",{exact:true}).waitFor();
    await page.click('[data-db-tab="2"]');
    if(!(await page.innerText(".edu-sql")).includes("<b>данные</b>"))throw Error("SQL должен выводиться как текст");
    await page.click('[data-db-tab="3"]');
    if(await page.innerText("[data-db-names]")!=="<b>Карточка</b>")throw Error("Имена форм должны выводиться как текст");
    await page.click('[data-db-tab="4"]');
    await page.locator("[data-db-names]").filter({hasText:"Оборот"}).waitFor();
    await page.click("#dvClose");
    await page.locator("#dvClose").waitFor({state:"detached"});
  }finally{await page.unroute(pattern);}
  await page.evaluate(()=>openGenerator("",true,"SQL · вычислительная ошибка"));
  await page.selectOption("#gnBloom","4");
  await page.click("#gnClose");
  await page.locator("#gnBloom").waitFor({state:"detached"});
  const codes=await page.evaluate(()=>competencyList("ОК 01, ПК 1.4 ОПК-6"));
  if(codes.join("|")!=="ОК 01|ПК 1.4|ОПК-6")throw Error("Коды СПО разорваны");
}

async function checkPictures(page) {
  const pattern = "**/api/work_image";
  const picture = await page.evaluate(() => {
    const canvas = document.createElement("canvas");
    canvas.width = 900;
    canvas.height = 1200;
    canvas.getContext("2d").fillRect(50, 50, 800, 100);
    return canvas.toDataURL();
  });
  await page.route(pattern, route => {
    const { page: i } = route.request().postDataJSON();
    return route.fulfill({ json: {
      src: i === 2 ? "data:image/png;base64,AAAA" : picture,
      transcript: `Страница ${i + 1}`, path: `Рисунок ${i + 1}.png`
    } });
  });
  try {
    await page.evaluate(() => {
      const pages = [0,1,2].map(i => ({ i, name: "Тетрадь.docx" }));
      openDrawer(`<div class="thumbs">${pages.map(p => `<button class="thumb" data-thumb="${p.i}"></button>`).join("")}</div>`);
      const old = settings().perf;
      settings().perf = { ...old, thumbs: false };
      try {
        workThumbnails({ id: "gallery", name: pages[0].name, text: "Полный текст работы", page_list: pages });
      } finally { settings().perf = old; }
    });
    await page.locator(".thumb-error").waitFor();
    if (await page.locator(".thumb img").count() !== 2) throw new Error("Пустые миниатюры в экономном режиме");
    await page.click('[data-thumb="1"]');
    await page.locator(".iv-frame img").waitFor();
    await page.keyboard.press("Space");
    if (await page.innerText(".iv-copy") !== "Страница 2") throw new Error("Нет расшифровки второй страницы");
    await page.keyboard.press("ArrowLeft");
    await page.locator(".iv-copy").getByText("Страница 1").waitFor();
    await page.click("#ivActual");
    await page.click("#ivTurn");
    if (await page.innerText("#ivScale") !== "100%" ||
        !await page.$eval(".iv-frame img", img => img.style.transform.includes("rotate(90deg)"))) throw new Error("Поворот или масштаб");
    await page.click("#ivFit");
    await page.keyboard.press("Space");
    if (await page.isVisible(".iv-photo") || await page.innerText(".iv-copy") !== "Полный текст работы") throw new Error("Не открыт текст работы");
    await page.click('[data-iv-mode="photo"]');
    await page.keyboard.press("ArrowRight");
    await page.locator(".iv-frame img").waitFor();
    if (await page.innerText("#ivCount") !== "2 / 3") throw new Error("Переход между страницами");
    await page.keyboard.press("Escape");
    if (await page.isVisible(".iv-veil") || !await page.isVisible("#drawer.on")) throw new Error("Esc должен закрыть только фото");
  } finally {
    await page.evaluate(() => closeDrawer());
    await page.unroute(pattern);
  }
}

async function api(method, payload = {}) {
  if (!token) {
    const response = await fetch(base + "/dev-session", { headers: { "X-Proverka-Client": "devserver" } });
    if (!response.ok) throw new Error("Сеанс стенда недоступен");
    token = (await response.json()).token;
  }
  const r = await fetch(`${base}/api/${method}`, { method: "POST", headers: { "X-Proverka-Session": token, "Content-Type": "application/json" }, body: JSON.stringify(payload) });
  const j = await r.json();
  if (j && j.error) throw new Error(`${method}: ${j.error}`);
  return j;
}

// Проверяем сигнал установщика без Windows и без скачивания пакетов.
async function checkSubjectLaunch(browser) {
  const page = await browser.newPage({ viewport: { width: 1100, height: 680 } });
  page.setDefaultTimeout(8000);
  const errors = [];
  page.on("pageerror", e => errors.push(e.message));
  await page.exposeFunction("devApi", api);
  await page.addInitScript(() => {
    const events = {};
    let pending = true, installed = false;
    window.installs = 0;
    window.relaunch = () => {
      pending = true;
      return events.subject_install_request({ payload: "{}" });
    };
    window.__TAURI__ = {
      event: { listen: async (name, cb) => { events[name] = cb; } },
      core: { invoke: async (_, { method, payload }) => {
        if (method === "take_subject_install_request") {
          const requested = pending;
          pending = false;
          return JSON.stringify(requested);
        }
        if (method === "subject_status") return JSON.stringify({ supported: true, installed, version: "Тест" });
        if (method === "subject_install") {
          window.installs++;
          events.subject_install({ payload: JSON.stringify({ index: 1, count: 10, package: "WinPython", done: 1, total: 2 }) });
          if (window.installs === 1) await new Promise((_, reject) => {
            window.interruptDownload = () => reject(new Error("Обрыв скачивания"));
          });
          installed = true;
          return "{}";
        }
        const data = await window.devApi(method, JSON.parse(payload));
        if (method === "state") data.settings.onboarded = false;
        return JSON.stringify(data);
      } },
    };
  });
  await page.goto(base);
  await page.locator("#frOk").waitFor();
  await page.evaluate(() => window.relaunch());
  if (await page.$("#drawer.on") || await page.evaluate(() => window.installs)) throw new Error("Установка перекрыла мастер");
  await page.click("#frSkip");
  const progress = page.locator("#drawer.on #subProgress");
  await progress.filter({ hasText: "50 %" }).waitFor();
  await page.evaluate(() => window.relaunch());
  await page.waitForFunction(() => document.querySelector("#subInstall")?.disabled);
  await page.waitForTimeout(650);
  if (await page.$("#frOk") || !(await progress.isVisible())) throw new Error("Прогресс скрыт при первом запуске");
  await page.evaluate(() => window.interruptDownload());
  await progress.filter({ hasText: "Обрыв скачивания" }).waitFor();
  await page.click("#subInstall");
  await page.locator("#sSubjects .chip.ok").waitFor();
  await page.evaluate(() => window.relaunch());
  await page.locator("#sSubjects .chip.ok").waitFor();
  if (await page.evaluate(() => window.installs) !== 2) throw new Error("Повторная установка среды");
  await page.click("#drawerClose");
  if (await page.$("#frOk")) throw new Error("Мастер открылся повторно");
  await page.reload();
  await page.locator("#frOk").waitFor();
  await page.keyboard.press("Escape");
  await progress.filter({ hasText: "50 %" }).waitFor();
  if (await page.evaluate(() => window.installs) !== 1) throw new Error("Не обработан запрос при закрытии мастера");
  await page.close();
  if (errors.length) throw new Error(errors.join("\n"));
}

(async () => {
  // журнал вымышленной группы: список, темы, оценки (в том числе дробные), свой столбец
  const g = "ИС-99";
  const names = ["Громобоев Тихон", "Лесовикова Марфа", "Медовиков Савва", "Пряничкова Ульяна"];
  await api("journal_roster", { group: g, names });
  await api("journal_topic", { group: g, code: "ПР1", action: "set", topic: { kind: "work", title: "Практическая работа 1", issued: "2026-09-10" } });
  await api("journal_topic", { group: g, code: "Тестирование по Разделу 1. Системы", action: "set", topic: { kind: "test", issued: "2026-09-20" } });
  await api("journal_topic", { group: g, code: "Пропущено пар", action: "set", topic: { kind: "custom", unit: "пар" } });
  const grades = [5, 4.5, 2.7, 3];
  for (let i = 0; i < names.length; i++) {
    await api("journal_set", { group: g, student: names[i], code: "ПР1", grade: grades[i], comment: i === 1 ? "Вариант?" : "" });
    await api("journal_set", { group: g, student: names[i], code: "Тестирование по Разделу 1. Системы", grade: 2 + i * 0.85 });
  }

  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (m) => { if (m.type() === "error" && !/favicon|Failed to load resource/.test(m.text())) errors.push(m.text()); });
  await page.goto(base);
  await page.evaluate(() => {
    const merge = xlPreviewMerges(["A1:XFD1048576", "B2:C4", "D4:C5", "ZZ1:ZZ2"], 3, 5, { 3: 0 });
    if (merge.covered.length !== 15 || merge.spans.A1?.cs !== 3 || merge.spans.A1?.rs !== 4
      || merge.spans.B2 || Object.keys(merge.spans).length !== 1) {
      throw new Error("Объединённые ячейки выходят за пределы видимой таблицы");
    }

    const body = document.createElement("div");
    const word = { M: { page: { w: 600, mr: 40, ml: 40 }, blocks: [{ pi: 1, runs: [{ r: 0, t: "Исходный текст" }] }] },
      zoom: 1, edit: true, dirty: false };
    document.body.append(body);
    try {
      const dirty = () => { word.dirty = true; };
      dvDrawWord(body, word, dirty);
      const editor = body.querySelector(".dv-page");
      editor.querySelector("[data-rp]").textContent = "Правка преподавателя";
      editor.dispatchEvent(new Event("input", { bubbles: true }));
      word.zoom = 1.4;
      word.edit = false;
      dvDrawWord(body, word, dirty);
      word.edit = true;
      dvDrawWord(body, word, dirty);
      const edits = dvParaEdits(editor, word.orig);
      if (!word.dirty || body.querySelector(".dv-page") !== editor || editor.style.transform !== "scale(1.4)"
        || !JSON.stringify(edits).includes("Правка преподавателя")) {
        throw new Error("Черновик Word не сохранился после изменения масштаба или режима правки");
      }
    } finally { body.remove(); }

    const run = S.run;
    try {
      S.run = { ...run, id: 2, seq: 20, snapshotSeq: -1, running: false, done: 3, progress: new Map(), workTokens: new Map() };
      updateRunState({ run_id: 1, run_seq: 99, running: true, done: 0, total: 3 });
      updateRunState({ run_id: 2, run_seq: 19, running: true, done: 0, total: 3 });
      if (S.run.running || S.run.done !== 3 || S.run.seq !== 20) {
        throw new Error("Поздний ответ запуска или устаревшее событие изменили завершённую проверку");
      }
      const current = { run_id: 2, run_seq: 20, running: false, run_done: 3, run_total: 3, paused: [],
        works: [{ id: "fixture", outcome: { status: "done" } }] };
      syncRunSnapshot(current);
      const older = syncRunSnapshot({ ...current, run_seq: 19, running: true,
        works: [{ id: "fixture", outcome: { status: "running" } }] });
      if (older.running || older.works[0].outcome.status !== "done") throw new Error("Старый снимок перезаписал результаты");
    } finally { S.run = run; }

    const shape = { x: 0, y: 0, w: 50, h: 25, ph: "title", fill: "#cc5577" };
    const render = (s) => dvSlide({ shapes: [s] }, { ratio: 0.6 }, 400);
    const valid = render(shape);
    if (!valid.includes("dv-ph-title") || !valid.includes("background:#cc5577")) {
      throw new Error("Пропали допустимые стили PowerPoint");
    }
    const unsupported = "unsupported Office style";
    const invalid = render({ ...shape, ph: unsupported, fill: unsupported, line: unsupported });
    if (invalid.includes(unsupported) || dvAlign(unsupported) !== "") {
      throw new Error("В просмотрщик попало недопустимое оформление");
    }
  });
  await page.waitForTimeout(1200);
  const docRoute = "**/api/doc_view";
  await page.route(docRoute, (route) => route.fulfill({ json: { kind: "text", text: "Материал для проверки", editable: false } }));
  await page.evaluate(() => {
    const add = window.addEventListener, remove = window.removeEventListener;
    const active = new Set();
    window.addEventListener = function (type, handler, options) {
      if (type === "resize") active.add(handler);
      return add.call(this, type, handler, options);
    };
    window.removeEventListener = function (type, handler, options) {
      if (type === "resize") active.delete(handler);
      return remove.call(this, type, handler, options);
    };
    window.viewerTest = {
      active,
      restore() { window.addEventListener = add; window.removeEventListener = remove; delete window.viewerTest; },
    };
  });
  try {
    for (let i = 0; i < 2; i++) {
      await page.evaluate(() => openDocView("fixture.txt"));
      await page.getByText("Материал для проверки").waitFor();
      if (await page.evaluate(() => window.viewerTest.active.size) !== 1) throw new Error("Ожидался один обработчик размера окна");
      await page.locator("#dvClose").click();
      await page.locator(".dv-veil").waitFor({ state: "detached" });
      if (await page.evaluate(() => window.viewerTest.active.size) !== 0) throw new Error("Закрытый просмотрщик удерживает обработчик окна");
    }
  } finally {
    await page.evaluate(() => window.viewerTest.restore());
    await page.unroute(docRoute);
  }
  await checkPictures(page);
  await require("./excel_review_smoke")(page);
  await require("./access_rpd_smoke")(page);
  await require("./batch_smoke")(page);
  await checkTeaching(page);
  await checkTeachingEditors(page);
  await require("./workflow_smoke")(page);
  const shot = async (name) => { if (shots) await page.screenshot({ path: `${shots}/${name}.png` }); };

  for (const v of ["tasks", "works", "model", "check", "report", "mcplog", "journal"]) {
    await page.click(`[data-view="${v}"]`);
    await page.waitForTimeout(700);
    const empty = await page.$eval("#view", (el) => el.innerText.trim().length === 0);
    if (v === "model") {
      await page.locator('[data-fold="validation"]').evaluate(el => {el.open = true;});
      await page.fill("#labSubject", "Математика");
      await page.press("#labSubject", "Enter");
      await page.click('[data-lab-tab="ctt"]');
      await page.locator("#cttGroup").waitFor();
      await page.click('[data-lab-tab="exam"]');
      const check = page.locator("#labCheck");
      if (await check.inputValue() !== "exact") throw new Error("Сверка по умолчанию");
      await check.selectOption("judge");
      await page.locator("#labJudgeModel").waitFor();
      await check.selectOption("algebra");
      if (await page.isVisible("#labJudgeModel") || !(await page.innerText("#labCheckHint")).includes("LaTeX")) throw new Error("Выбор способа сверки");
    }
    if (empty) errors.push(`пустой экран: ${v}`);
    if (v === "model") for (const id of ["#ansStyle", "#learnOn", "#trialBtn", "#reuseCopies"]) if (!(await page.$(id))) errors.push(`в «Нейросеть и MCP» нет ${id}`);
    await shot(`view-${v}`);
  }
  // журнал: группа, клетки, шапка, значок «в?»
  await page.click(`[data-g="${g}"]`).catch(() => {});
  await page.waitForTimeout(600);
  const cells = await page.$$eval(".jt td.cell .gm", (x) => x.map((e) => e.textContent));
  if (!cells.includes("2,7")) errors.push(`в журнале нет дробной оценки 2,7: ${cells.join(" ")}`);
  if (!(await page.$(".jt td.cell .nv"))) errors.push("нет значка «в?» у отзыва «Вариант?»");
  if (!(await page.$$eval(".th-code", (x) => x.some((e) => e.textContent === "Тест Р1")))) errors.push("длинное название теста не сократилось до «Тест Р1»");
  await shot("journal");
  await page.click('[data-jexp="preview"]');
  await page.locator(".jp-grid").filter({hasText: (await page.locator("#jeSemMode").inputValue()) === "template" ?
    "Средний по работам и тестам" : "Сдано, %"}).waitFor();
  await shot("journal-xlsx");
  await page.click('[data-layout="docx"]');
  await page.locator(".jp-a4").filter({hasText:"Преподаватель"}).waitFor();
  await page.check("#jp-round_average");
  await page.locator(".jp-a4").filter({hasText:"Успеваемость"}).waitFor();
  await shot("journal-docx");
  await page.click("#jpClose");
  // окна: Moodle ⇄ журнал, должники, тема
  for (const [btn, name] of [["#jMoodle", "moodle"], ["#jTopics", "topics"]]) {
    const b = await page.$(btn);
    if (!b) continue;
    await b.click();
    await page.waitForTimeout(600);
    await shot(name);
    if (name === "moodle") {
      await page.click("#mjClose");
      await page.locator("#mjClose").waitFor({ state: "detached" });
    } else {
      await page.keyboard.press("Escape");
      await page.locator(".modal-veil.on").waitFor({ state: "hidden" });
    }
  }
  // настройки (Moodle напрямую, резервные копии, переносной режим)
  await page.click("#setBtn");
  await page.waitForTimeout(800);
  if (!(await page.$("#sMws"))) errors.push("в настройках нет раздела «Moodle напрямую»");
  if (await page.locator("#soundStudio [data-signal]").count() !== 4 || !(await page.$("#sndGenerate"))) {
    errors.push("Недоступны сигналы проверки или генерация звуков");
  }
  await shot("settings");
  await page.click("#sExp");
  const protection = page.locator('[data-part="encrypt"]');
  const keys = page.locator('[data-part="keys"]');
  if (await protection.isChecked()) throw new Error("Шифрование включилось без настройки");
  await keys.check();
  if (!await protection.isChecked() || !await protection.isDisabled()) throw new Error("Экспорт открытых ключей");
  await keys.uncheck();
  if (await protection.isChecked() || await protection.isDisabled()) throw new Error("Не восстановлен выбор шифрования");
  await protection.check();
  await page.click('.modal-veil.on [data-r="0"]');
  await page.waitForTimeout(400);
  // архив прошлых лет
  await page.click('[data-view="works"]');
  await page.waitForTimeout(500);
  await page.click("#arcBtn");
  await page.waitForTimeout(600);
  await shot("archive");

  await checkLookAndMotion(browser);
  await require("./dialog_keyboard_smoke")(browser,base);
  await require("./journal_layout_smoke")(browser, base);
  await require("./visual_layout_smoke")(browser, base, shots);
  await require("./review_filters_smoke")(browser);
  await checkSubjectLaunch(browser);
  await require("./journal_insights_smoke")(browser,base);
  await require("./submission_smoke")(browser,base);
  await require("./moodle_drop_smoke")(browser,base);
  await require("./pdf_viewer_smoke")(browser,base);
  await require("./review_card_smoke")(browser,base);
  await browser.close();
  if (errors.length) {
    console.error("Ошибки интерфейса:\n - " + errors.join("\n - "));
    process.exit(1);
  }
  // Отдельные чистые профили: запуск моделей и восстановление копии не изменяют основную сессию.
  const {execFileSync} = require("node:child_process");
  const path = require("node:path");
  for (const test of ["drawio_smoke.js", "diagram_formats_smoke.js", "legacy_office_smoke.js", "pptx_fidelity_smoke.js", "ppt_reference_smoke.js", "smartart_grid_smoke.js", "open_formats_smoke.js", "source_formats_smoke.js", "raster_formats_smoke.js", "grading_gate_smoke.js", "backup_restore_smoke.js", "revision_smoke.js", "journal_attendance_smoke.js", "assignment_scope_smoke.js", "platform_smoke.js", "curriculum_transfer_smoke.js", "attestation_smoke.js", "attestation_score_source_smoke.js", "journal_semester_import_smoke.js", "journal_assign_subject_smoke.js", "journal_group_attestation_smoke.js", "journal_student_profile_smoke.js", "passport_intervals_smoke.js", "journal_debt_export_smoke.js", "schedule_sections_smoke.js", "journal_period_averages_smoke.js", "journal_template_smoke.js", "export_result_smoke.js", "editions_smoke.js", "check_safety_smoke.js", "scoped_topics_smoke.js"]) {
    execFileSync(process.execPath,[path.join(__dirname,test)],{stdio:"inherit",timeout:180000});
  }
  console.log("Интерфейс: всё открылось без ошибок");
})().catch((e) => { console.error(e); process.exit(1); });
