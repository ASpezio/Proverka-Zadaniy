/* Карточка работы. Текст замечания — подсказка для поиска, не источник
 * доказательств, пути, HTML или команд. Сохранённая оценка не меняется. */
"use strict";

const ReviewWorkspace = (() => {
  const base = path => path.split(/[\\/]/).pop();
  const missing = reason => ({note: "Подтверждение не найдено." + (reason ? " " + reason : "")});
  const norm = s => s.toLowerCase().replace(/ё/g,"е");
  const short = s => String(s).length > 420 ? String(s).slice(0,417) + "…" : String(s);
  let current = null;

  // Старые проверки могут не иметь quotes. Из текста модели берём только
  // дословные цитаты. Не подбираем похожие слова или фрагмент середины.
  function findQuote(source, {item, text}) {
    const literals = [item.quote, item.snippet, ...(item.quotes || []).map(q => q.text || q)];
    if (!literals.some(Boolean)) {
      for (const match of text.matchAll(/«([^»]{6,600})»|"([^"\n]{6,600})"|“([^”]{6,600})”/gu)) {
        literals.push(match[1] || match[2] || match[3]);
        if (literals.length >= 12) break;
      }
    }
    const haystack = norm(source);
    let repeated = false;
    for (const literal of literals.slice(0,12)) {
      if (typeof literal !== "string") continue;
      const key = norm(literal.trim().replace(/^[«"“\x60](.*)[»"”\x60]$/su,"$1").replace(/\s+/gu, " "));
      if (key.length < 6 || key.length > 600) continue;
      const first = haystack.indexOf(key);
      if (first < 0) continue;
      if (haystack.indexOf(key,first+1) >= 0) { repeated = true; continue; }
      const quote = source.slice(first,first+key.length);
      if (norm(quote) === key) return {quote, label:"Текст работы", detail:`«${quote}»`};
    }
    return missing(repeated ? "Фрагмент встречается несколько раз. Точное место не определено." : "");
  }

  // Тип обязателен: в Access форма и отчёт могут называться одинаково.
  function databaseRef(text,subject) {
    // Собственная диагностика проверок Access использует некавыченные
    // «Таблица Имя», «Имя.Поле · тип» и «Связь Таблица.Поле → Таблица.Поле».
    if (subject) {
      const field = /^([^.]{1,64})\.([^.]{1,64}) · /u.exec(text);
      if (field) return {key:"tables",title:"Таблица",tab:0,name:field[1],field:field[2]};
      const rel = /^Связь (.{1,129}) → (.{1,129})$/u.exec(text);
      if (rel) return {key:"relations",title:"Связь",tab:1,from:rel[1],to:rel[2]};
      if (text.startsWith("Таблица ")) return {key:"tables",title:"Таблица",tab:0,name:text.slice(8)};
    }
    const m = /(?:^|[^\p{L}])(таблиц[аыуе]|форм[аыуе]|запрос(?:а|е|у)?|отч[её]т(?:а|е|у)?)(?![\p{L}\d_])\s*[:№]?\s*(?:«([^»]{1,64})»|"([^"]{1,64})"|“([^”]{1,64})”|\[([^\]]{1,64})\]|'([^']{1,64})'|([\p{L}_][\p{L}\d_]{0,63})(?=$|[.,;:]))/iu.exec(text);
    if (!m) return null;
    const type = m[1].toLowerCase();
    const [key, title, tab] = type.startsWith("табл") ? ["tables","Таблица",0] :
      type.startsWith("запрос") ? ["queries","Запрос",2] :
      type.startsWith("форм") ? ["forms","Форма",3] : ["reports","Отчёт",4];
    return {key,title,tab,name:m.slice(2).find(Boolean)};
  }

  function verifyObject(db, ref) {
    if (db.kind !== "access") return missing();
    if (ref.key === "relations") {
      const rel = db.relations.filter(r => r.from === ref.from && r.to === ref.to);
      return rel.length === 1 ? {object:ref,detail:`Связь ${rel[0].from} → ${rel[0].to}`} : missing();
    }
    const names = (db[ref.key] || []).map(o => typeof o === "string" ? o : o.name);
    const indices = names.flatMap((name,i) => name?.toLowerCase() === ref.name.toLowerCase() ? [i] : []);
    if (indices.length !== 1) return missing("Нет однозначного совпадения в списке объектов базы.");
    const index = indices[0];
    const name = names[index];
    let detail = `${ref.title} «${name}»`;
    if (ref.field) {
      const field = db.tables[index].fields.filter(f => f.name.toLowerCase() === ref.field.toLowerCase());
      if (field.length !== 1) return missing("Поле с таким именем не найдено.");
      detail += ` · поле «${field[0].name}», тип: ${field[0].type}`;
    }
    return {object:{...ref,index,name},detail};
  }

  function verifyCell(model, cell) {
    if (model.kind !== "xlsx") return missing();
    const sheets = model.sheets || [];
    if (cell.sheet == null && sheets.length !== 1) return missing("Лист не указан. Выберите его по ссылке с адресом ячейки.");
    const found = cell.sheet ? sheets.filter(s => s.name.toLowerCase() === cell.sheet.toLowerCase()) : sheets.slice(0,1);
    if (found.length !== 1) return missing("Указанный лист не найден.");
    const sheet = found[0];
    if (!cell.ref) return {sheet:sheets.indexOf(sheet), detail:`Лист «${sheet.name}»`};
    const data = sheet.cells?.[cell.ref];
    if (!data || (!data.f && !String(data.v ?? data.raw ?? "").trim()))
      return missing("В предпросмотре нет данных по этому адресу.");
    const parts = [sheet.name + "!" + cell.ref];
    if (data.f && data.raw) parts.push("формула: " + short(data.raw));
    if (data.v !== "" && data.v != null) parts.push("значение: " + short(data.v));
    if (parts.length === 1) return missing();
    return {cell:{ref:cell.ref, sheet:sheet.name}, detail:parts.join(" · ")};
  }

  function criteria(w) {
    if (w.outcome?.llm?.rubric?.length) return "";
    const template = w.free_check ? w.free_rubric : settings().rubrics?.[w.assignment_id];
    const common = settings().criteria || "";
    const general = window.BlindReview?.active() ? window.BlindReview.redact(common) : common;
    const items = template?.enabled !== false && Array.isArray(template?.items) ? template.items : [];
    return `<h3 class="sec" id="wkCriteria">Критерии</h3>${items.length
      ? `<p class="small muted">Текущий шаблон${template.title ? ": " + esc(template.title) : ""}. Баллы по критериям не выставлены.</p>
         <ul class="wk-criteria">${items.map(c => `<li><b>${esc(c.name)}</b> · до ${esc(c.max)} б.${c.desc ? "<br>" + esc(c.desc) : ""}</li>`).join("")}</ul>`
      : `<p class="small muted">Разбивки по критериям нет.${w.free_check && w.free_note ? " Пожелание: " + esc(w.free_note) : ""}</p>
         ${general ? `<details><summary>Общие критерии в текущих настройках</summary><div class="work-text">${esc(general)}</div></details>` : ""}`}`;
  }

  function create(w) {
    const paths = [...new Set([w.path,...(w.source_paths || [])].filter(Boolean))];
    const blind = !!window.BlindReview?.active();
    const filename = path => blind ? "Файл " + (paths.indexOf(path)+1) : base(path);
    const proofs = [];
    let root, host, textBox, files, viewer, cached, masked = blind, alive = true;
    let navigation = 0, lookup = 0, normalizedText;
    const panel = (legend, html) => `<section class="wk-preview" aria-label="Работа студента">
      <div class="wk-bar">
        <select class="input select sm lock-ok" id="wkFile" aria-label="Файлы работы">${paths.map((path, i) =>
          `<option value="${i}">${esc(filename(path))}</option>`).join("")}</select>
        <div class="seg" role="group" aria-label="Вид работы">
          <button type="button" class="lock-ok" id="wkDoc" title="Открыть файл внутри карточки">Документ</button>
          <button type="button" class="lock-ok" id="wkText" title="Извлечённый текст со всеми выделениями">Текст</button>
        </div>
        <button type="button" class="btn ghost sm lock-ok" id="wkExpand" title="Открыть выбранный документ отдельно для просмотра и правки">Развернуть</button>
      </div>
      <p class="small muted" role="status" id="wkNotice" hidden></p>
      <div id="wkReader"></div>
      <div id="wkSnapshot" hidden>${legend}<div class="work-text" id="wdText" tabindex="0" aria-label="Текст работы">${html || "Извлечённого текста нет."}</div></div>
    </section>
    <section class="wk-review" aria-label="Проверка работы">
      <nav class="wk-nav" aria-label="Разделы проверки">
        <button class="btn sm ghost lock-ok" data-wk-go="wkCriteria">Критерии</button>
        <button class="btn sm ghost lock-ok" data-wk-go="wkRemarks">Замечания</button>
        <button class="btn sm ghost lock-ok" data-wk-go="wkGrade">Оценка</button>
      </nav>
      <div class="wk-details" tabindex="0">`;
    const proof = info => {
      const n = proofs.push(info) - 1;
      return `<span class="wk-proof"><button type="button" class="lock-ok" data-proof="${n}" aria-expanded="false"
        aria-controls="wkSource${n}">Почему так решил?</button>
        <span class="wk-source" role="status" id="wkSource${n}" hidden></span></span>`;
    };

    function read(path) {
      // Не принимаем путь от модели. Держим только один документ и используем
      // одну и ту же модель для проверки адреса и отрисовки его на экране.
      if (!paths.includes(path)) throw Error("Нет такого файла в работе");
      if (cached?.path !== path) {
        const slot = {path, promise:api("doc_view", {path})};
        cached = slot;
        slot.promise.catch(() => { if (cached === slot) cached = null; });
      }
      return cached.promise;
    }
    async function resolve(info) {
      const {text, item, books, cells} = info;
      const rejected = item.hallucinated || item.quotes?.some(q => q?.hallucinated);
      const dbs = paths.filter(path => /\.(?:accdb|mdb)$/i.test(path));
      const ref = dbs.length && databaseRef(text,info.source === "access");
      const sheet = !cells.length && /(?:^|[^\p{L}])лист(?:а|е)?\s+[«“"]([^»”"]{1,31})[»”"]/iu.exec(text);
      if (ref || cells.length || (sheet && books.length)) {
        if (masked) return missing("В режиме без имён оригинал скрыт. Чтобы сверить адрес, откройте «Документ».");
        const named = ref ? dbs.filter(p => text.startsWith(base(p) + ": ")) : [];
        const candidates = ref ? named.length ? named : dbs : books;
        if (candidates.length !== 1) return missing("Не удалось однозначно определить файл работы.");
        const path = candidates[0], model = await read(path);
        const result = ref ? verifyObject(model,ref) : verifyCell(model,cells[0] || {sheet:sheet[1]});
        // Даже если имя есть в базе, оно могло отсутствовать в извлечённом
        // тексте. Отказ проверки цитат остаётся в силе и виден преподавателю.
        return {...result, path, model, rejected, label:filename(path) + " · текущий файл"};
      }
      if (rejected || info.source === "access") return missing();
      normalizedText ??= (w.text || "").replace(/\s+/gu," ");
      return findQuote(normalizedText,info);
    }

    function mode(doc, notice = "") {
      host.hidden = !doc;
      textBox.hidden = doc;
      for (const [id, on] of [["#wkDoc",doc], ["#wkText",!doc]]) {
        const btn = $(id,root);
        btn.classList.toggle("on",on);
        btn.setAttribute("aria-pressed",String(on));
      }
      const note = $("#wkNotice",root);
      note.hidden = !notice;
      note.textContent = notice;
    }
    function disposeViewer() {
      viewer?.dispose?.();
      viewer = null;
      host.replaceChildren();
    }
    async function allowOriginal() {
      if (!masked) return true;
      if (!await askConfirm("Имя студента может быть видно в оригинале файла. Всё равно показать оригинал в этой карточке?", {ok:"Показать оригинал",cancel:"Оставить без имён"})) return false;
      if (!alive) return false;
      masked = false;
      return true;
    }
    async function show(path, target = {}) {
      if (!path || !alive || !paths.includes(path)) return;
      const step = ++navigation;
      if (masked && !await allowOriginal()) { files.value = "0"; return; }
      if (!alive || step !== navigation) return;
      files.value = String(paths.indexOf(path));
      mode(true);
      try {
        if (viewer?.path !== path || (target.model && target.model !== viewer?.model)) {
          disposeViewer();
          host.innerHTML = '<div class="thinking"><div class="spinner"></div>Открываю документ…</div>';
          const model = target.model || await read(path);
          if (!alive || step !== navigation) return;
          viewer = {path,root:host,model};
          await openDocView(path,{title:filename(path),inline:viewer,originalConfirmed:true});
        }
        if (!alive || step !== navigation) return;
        viewer.jump?.(target);
      } catch (_) {
        if (!alive || step !== navigation) return;
        disposeViewer();
        mode(false,"Оригинал не открылся. Показан текст из карточки работы.");
      }
    }
    function showText() {
      ++navigation;
      mode(false,masked ? "Режим без имён. Оригинал может содержать ФИО." : "");
    }
    function showQuote(result,item) {
      ++navigation;
      for (const el of $$("mark.criterion-mark",root)) el.replaceWith(...el.childNodes);
      const criterion = {...item,quote:result.quote};
      if (!host.hidden && markCriterion($(".dv-page, .dv-slide",host), criterion, true)) return;
      showText();
      markCriterion($("#wdText",root),criterion,true);
    }
    async function explain(button) {
      const out = button.nextElementSibling;
      const expanded = button.getAttribute("aria-expanded") === "true";
      button.setAttribute("aria-expanded",String(!expanded));
      out.hidden = expanded;
      if (expanded) return;
      const info = proofs[+button.dataset.proof], step = ++lookup, view = navigation;
      out.textContent = "Сверяю с работой…";
      let result;
      try { result = await resolve(info); }
      catch (_) { result = missing("Не удалось прочитать файл работы."); }
      if (!alive || out.hidden) return;
      if (result.note) { out.textContent = result.note; return; }
      const heading = document.createElement("b");
      heading.textContent = result.label;
      const detail = document.createElement("span");
      detail.textContent = result.detail;
      out.replaceChildren(heading,detail,result.rejected
        ? "Подтверждение не найдено. Этот адрес есть в файле, но цитата не прошла проверку."
        : "Сверьте вывод по найденному источнику.");
      if (step !== lookup || view !== navigation) return;
      if (result.quote) showQuote(result,info.item);
      else await show(result.path,result);
    }
    async function expand(path) {
      if (!alive || !path || !await allowOriginal()) return;
      ++navigation;
      if (photoPath(path)) return openDocView(path, {title:filename(path),originalConfirmed:true});
      disposeViewer();
      cached = null;
      await openDocView(path,{title:filename(path),originalConfirmed:true,onClose:() => {
        if (!alive) return;
        for (const button of $$("[data-proof]",root)) {
          button.setAttribute("aria-expanded","false");
          button.nextElementSibling.hidden = true;
        }
        show(path);
      }});
    }
    function mount(container) {
      root = container;
      host = $("#wkReader",root);
      textBox = $("#wkSnapshot",root);
      files = $("#wkFile",root);
      const currentPath = () => paths[+files.value];
      const focus = $("#drawerClose");
      const previous = document.activeElement;
      current = {close() {
        alive = false;
        disposeViewer();
        cached = null;
        if (previous?.isConnected && !root.contains(previous)) previous.focus({preventScroll:true});
      }};
      for (const btn of $$("[data-wk-go]",root)) {
        const target = btn.dataset.wkGo === "wkRemarks" ? $("[data-wk-remarks]",root) : document.getElementById(btn.dataset.wkGo);
        if (!target) { btn.hidden = true; continue; }
        target.tabIndex = -1;
        btn.onclick = () => {
          target.scrollIntoView({block:"start",behavior:reducedMotion() ? "instant" : "smooth"});
          target.focus({preventScroll:true});
        };
      }
      for (const btn of $$("[data-proof]",root)) btn.onclick = () => explain(btn);
      for (const row of $$("[data-rubric-jump]",root)) {
        row.onclick = e => { if (!e.target.closest(".wk-proof")) $("[data-proof]",row)?.click(); };
      }
      files.onchange = () => show(currentPath());
      $("#wkText",root).onclick = showText;
      $("#wkDoc",root).onclick = () => show(currentPath());
      $("#wkExpand",root).onclick = () => expand(currentPath());
      for (const a of $$("[data-review-file]",root)) a.onclick = e => {
        e.preventDefault();
        show([w.path,...(w.source_paths || [])][+a.dataset.reviewFile]);
      };
      focus.focus({preventScroll:true});
      if (masked || !paths.length) showText();
      else show(paths[0]);
    }
    return {panel,proof,mount,showText,expand,show,criteria:() => criteria(w)};
  }

  function close() { current?.close(); current = null; }
  return {create,close};
})();
