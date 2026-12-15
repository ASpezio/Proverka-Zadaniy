/* Статический просмотр: никакой автоматизации Access, HTML из документов
 * или выполнения VBA, событий, выражений и сохранённых запросов. */
"use strict";

const accessPreview = (() => {
  // SaveAsText: координаты заданы в твипах. Читаем только геометрию,
  // подпись и имя поля внутри секций, не блоки стилей по умолчанию.
  function readForm(text) {
    if (!text || text.length > 4_000_000) throw Error("Нужен текстовый макет формы SaveAsText до 4 млн знаков.");
    const sections = [], stack = [];
    const kinds = new Set(["Label", "TextBox", "ComboBox", "ListBox", "CommandButton", "CheckBox",
      "OptionButton", "ToggleButton", "Subform", "Image", "TabCtl", "Rectangle"]);
    let count = 0, form = false;
    for (const raw of text.split(/\r\n?|\n/)) {
      const line = raw.trim();
      if (/^CodeBehindForm\b/i.test(line)) break;
      const block = line.match(/^(?:\w+\s*=\s*)?Begin(?:\s+(\w+))?$/i);
      if (block) {
        if (stack.length > 100) throw Error("Слишком глубокая вложенность в макете.");
        const type = block[1] || "";
        const item = { type };
        if (type === "Form" && !stack.length) form = true;
        if (form && /^(Section|FormHeader|FormFooter|PageHeader|PageFooter|BreakHeader|BreakFooter)$/.test(type)) {
          if (sections.length >= 100) throw Error("В форме больше 100 секций.");
          item.controls = [];
          sections.push(item);
        } else if (form && kinds.has(type)) {
          const section = stack.findLast(x => x.controls);
          if (section) {
            if (++count > 1200) throw Error("В форме больше 1200 элементов.");
            section.controls.push(item);
          }
        }
        stack.push(item);
        continue;
      }
      if (/^End$/i.test(line)) {
        stack.pop();
        if (form && !stack.length) break;
        continue;
      }
      const node = stack.at(-1);
      if (!node) continue;
      const box = line.match(/^(Left|Top|Width|Height)\s*=\s*(-?\d+)$/i);
      if (box) node[box[1].toLowerCase()] = Math.min(3000, Math.max(0, Math.round(Number(box[2]) / 15)));
      const label = line.match(/^(Name|Caption|ControlSource)\s*=\s*"(.{0,1024})"$/i);
      if (label) node[label[1].toLowerCase()] = label[2].replace(/""|\\"/g, '"');
    }
    if (!count) throw Error("В TXT не найден макет формы. Нужен экспорт формы Access через SaveAsText или PDF.");
    return sections.filter(s => s.controls.length);
  }

  // Только обычные DOM-элементы. Даже формула, путь к картинке, имя
  // макроса или HTML из БД никогда не становятся кодом, ссылкой или src.
  function drawLayout(target, model, report, title) {
    const box = document.createElement("div");
    box.className = "db-layout";
    const sheet = document.createElement("div");
    sheet.className = report ? "db-sheet db-report" : "db-sheet";
    if (model.width) sheet.style.minWidth = model.width + "px";
    if (title) {
      const heading = document.createElement("div");
      heading.className = "db-object-title";
      heading.textContent = model.caption || title;
      sheet.append(heading);
      if (model.recordsource) {
        const source = document.createElement("div");
        source.className = "db-source";
        source.textContent = "Источник записей: " + model.recordsource;
        sheet.append(source);
      }
    }
    const descriptions = ["Область данных", "Заголовок", "Примечание", "Верхний колонтитул",
      "Нижний колонтитул", "Заголовок группы", "Примечание группы"];
    const placeholder = { Image:"▧", Subform:report ? "Подотчёт" : "Подформа",
      Unsupported:"Неподдерживаемый элемент", Page:"Страница" };
    let count = 0, partial = 0;
    for (const section of model.sections) {
      if (!section.controls.length && !section.height && model.sections.length > 1) continue;
      const caption = document.createElement("h4");
      caption.textContent = descriptions[section.section - 152] || section.name || "Область формы";
      if (section.name) caption.title = section.name;
      const grid = document.createElement("div");
      grid.className = "db-section";
      if (section.background) grid.style.backgroundColor = section.background;
      let bottom = section.height || 0, right = model.width || 0;
      for (const item of section.controls) {
        const {left = 0, top = 0, width = 110, height = 22, type} = item;
        const el = document.createElement("span");
        el.className = "db-control db-" + type;
        const name = item.caption || item.controlsource || item.name;
        const fallback = placeholder[type];
        if (fallback) ++partial;
        ++count;
        el.title = [item.name, item.caption, item.controlsource].filter(Boolean).join(" · ");
        const prefix = type === "CheckBox" ? "☐ " : type === "OptionButton" ? "○ " : "";
        if (!["Line","Rectangle","TabCtl","OptionGroup"].includes(type)) {
          el.textContent = prefix + (fallback ? [fallback,name].filter(Boolean).join(": ") : name || "Поле");
        }
        Object.assign(el.style, {left:left+"px", top:top+"px", width:Math.max(width,1)+"px", height:Math.max(height,1)+"px"});
        if (item.fontSize) el.style.fontSize = item.fontSize + "pt";
        if (type === "Image") {
          el.title = "Изображение: " + el.title;
          el.textContent = "▧";
        }
        if (item.bold) el.style.fontWeight = "700";
        if (item.background && type !== "Label") el.style.backgroundColor = item.background;
        if (item.color) el.style.color = item.color;
        grid.append(el);
        bottom = Math.max(bottom, top + height);
        right = Math.max(right, left + width);
      }
      grid.style.height = Math.max(8, bottom) + "px";
      grid.style.minWidth = right + "px";
      sheet.append(caption, grid);
    }
    box.append(sheet);
    target.replaceChildren(box);
    // Шрифт Access может отсутствовать в системе. Умещаем короткие
    // подписи в их ячейках, полное название доступно и по наведению.
    const fit = [];
    for (const el of sheet.querySelectorAll(".db-Label, .db-CommandButton")) {
      if (el.clientWidth && el.scrollWidth > el.clientWidth) {
        const size = parseFloat(getComputedStyle(el).fontSize);
        fit.push([el, Math.max(10, Math.floor(size * el.clientWidth / el.scrollWidth))]);
      }
    }
    for (const [el, size] of fit) el.style.fontSize = size + "px";
    return count ? "Элементов: " + count + (partial ? ", показаны условно: " + partial : "") + "." : "В секциях нет элементов.";
  }

  function open(root, db, form, selectedName) {
    const kind = form ? "forms" : "reports", names = db[kind];
    const owner = db.path && works().find(w => w.path === db.path || w.source_paths?.includes(db.path));
    const valid = path => (form ? /\.(pdf|txt)$/i : /\.pdf$/i).test(path);
    const paths = owner ? [owner.path, ...(owner.source_paths || [])].filter(valid) : [];
    const base = path => path.split(/[\\/]/).pop();
    const label = form ? "формы" : "отчёта";
    const text = form
      ? "Если нужен печатный вид или не читается макет, откройте PDF либо экспорт формы Access в TXT (SaveAsText)."
      : "Для точного печатного вида с данными откройте готовый PDF отчёта.";
    const available = Array.isArray(names) && names.length;
    root.innerHTML = '<div class="db-preview">' +
      '<div data-db-names class="section-actions db-names"></div>' +
      '<div class="small" role="status" data-db-status></div><div data-db-view></div>' +
      '<details class="db-fallback"' + (available ? "" : " open") + '><summary>Открыть готовую выгрузку</summary>' +
      '<p class="small muted">' + text + '</p>' +
      '<div class="section-actions"><button class="btn sm" data-db-file>Выбрать ' + (form ? 'TXT или PDF' : 'PDF') + ' ' + label + '</button>' +
      (paths.length ? '<select class="input select sm" aria-label="Выгрузки в работе" data-db-sources><option value="">Из файлов работы…</option>' +
        paths.map((p,i) => '<option value="' + i + '">' + esc(base(p)) + '</option>').join("") + '</select>' : "") +
      '</div></details></div>';
    const panel = $(".db-preview", root), q = s => $(s,panel);
    const status = q("[data-db-status]"), view = q("[data-db-view]");
    const list = q("[data-db-names]");
    if (available) {
      for (const name of names) {
        const button = document.createElement("button");
        button.className = "btn sm";
        button.textContent = name;
        button.setAttribute("aria-pressed", "false");
        button.onclick = () => showObject(button, name);
        list.append(button);
      }
      status.textContent = form ? "Выберите форму, чтобы увидеть её макет из базы." : "Выберите отчёт, чтобы увидеть его макет из базы.";
    } else {
      list.textContent = db.layout_error || (Array.isArray(names) ? "В этом разделе объектов нет." : "Список объектов недоступен.");
    }
    function select(active) {
      for (const b of list.children) {
        b.setAttribute("aria-pressed", String(b === active));
        b.classList.toggle("primary", b === active);
      }
    }
    async function showObject(button, name) {
      stop();
      const seq = version;
      select(button);
      if (q("[data-db-sources]")) q("[data-db-sources]").value = "";
      view.replaceChildren();
      status.textContent = "Читаю макет из базы…";
      try {
        const model = await api("doc_view", {path:db.path, access_object:{kind, name}});
        if (version !== seq || !panel.isConnected) return;
        const result = drawLayout(view, model, !form, name);
        status.textContent = "Макет из базы. " + result + " Поля показаны по именам, без выполнения запросов и макросов.";
        q(".db-fallback").open = false;
      } catch (e) {
        if (version !== seq || !panel.isConnected) return;
        status.textContent = "«" + name + "»: " + String(e);
        q(".db-fallback").open = true;
      }
    }

    let loading, render, version = 0;
    function stop() {
      version++;
      render?.cancel();
      loading?.destroy().catch(() => {});
      render = loading = null;
    }
    async function show(path) {
      if (!path || !panel.isConnected) return;
      stop();
      const seq = version, current = () => seq === version && panel.isConnected;
      view.replaceChildren();
      select(null);
      status.textContent = "Открываю выгрузку…";
      try {
        if (!valid(path)) throw Error("Выберите " + (form ? "TXT или PDF." : "PDF."));
        const file = await api("doc_view", {path});
        if (!current()) return;
        if (form && /\.txt$/i.test(path)) {
          drawLayout(view, {sections:readForm(file.text)}, false);
          status.textContent = base(path) + " · схема, не точная копия. Поведение элементов не проверялось.";
          return;
        }
        if (file.kind !== "pdf") throw Error("Нужен файл PDF.");
        const lib = await import("./vendor/pdf.min.js");
        if (!current()) return;
        lib.GlobalWorkerOptions.workerSrc = "./vendor/pdf.worker.min.js";
        loading = lib.getDocument({data:b64ToBytes(file.b64), isEvalSupported:false, enableXfa:false});
        const doc = await loading.promise;
        if (!current()) return;
        status.textContent = base(path) + " · выгрузка PDF, только просмотр. Соответствие базе проверьте по содержанию.";
        view.innerHTML = '<div class="section-actions db-pages"><button class="btn sm" data-prev>Назад</button>' +
          '<span aria-live="polite"></span><button class="btn sm" data-next>Далее</button></div><div class="db-page"></div>';
        const prev = q("[data-prev]"), next = q("[data-next]"), page = q(".db-page");
        let index = 1;
        async function draw(n) {
          prev.disabled = next.disabled = true;
          try {
            const pg = await doc.getPage(n);
            if (!current()) return;
            const size = pg.getViewport({scale:1});
            const scale = Math.min(2, 3600 / Math.max(size.width, size.height));
            const viewport = pg.getViewport({scale});
            const canvas = document.createElement("canvas");
            canvas.width = Math.ceil(viewport.width);
            canvas.height = Math.ceil(viewport.height);
            canvas.setAttribute("aria-label", "Страница " + n);
            render = pg.render({canvasContext:canvas.getContext("2d"), viewport});
            await render.promise;
            if (!current()) return;
            render = null;
            page.replaceChildren(canvas);
            index = n;
            q(".db-pages span").textContent = "Страница " + n + " из " + doc.numPages;
          } catch (e) {
            if (current()) status.textContent = "Не удалось показать страницу " + n + ": " + String(e);
          } finally {
            if (current()) {
              prev.disabled = index <= 1;
              next.disabled = index >= doc.numPages;
            }
          }
        }
        prev.onclick = () => draw(index - 1);
        next.onclick = () => draw(index + 1);
        await draw(1);
      } catch (e) {
        if (current()) { stop(); status.textContent = String(e); }
      }
    }
    q("[data-db-file]").onclick = async () => {
      try {
        const [file] = await pickFiles({multiple:false, title:"Статическая выгрузка "+label,
          only:[{name:"Выгрузка Access", extensions:form ? ["txt","pdf"] : ["pdf"]}]});
        if (file) { if (q("[data-db-sources]")) q("[data-db-sources]").value = ""; await show(file); }
      } catch (e) { status.textContent = String(e); }
    };
    q("[data-db-sources]")?.addEventListener("change", e => {
      if (e.target.value !== "") show(paths[+e.target.value]);
      else { stop(); status.textContent = ""; view.replaceChildren(); }
    });
    if (selectedName) {
      const match = [...list.children].find(button => button.textContent === selectedName);
      if (match) showObject(match,selectedName);
    }
    return stop;
  }
  return {open};
})();
