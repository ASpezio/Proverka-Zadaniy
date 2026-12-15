/* Слепая проверка — только представление. Ни карта имён, ни псевдонимы
 * не подменяют данные в ядре. Обезличивание запросов модели настраивается отдельно. */
"use strict";

window.BlindReview = (() => {
  const people = new Map(), aliases = new Map(), personal = new Map();
  const comments = new WeakMap();
  let snapshot, rows, revealed = new Map();
  const active = () => settings().blind_review === true;
  const clean = s => String(s || "").trim().toLowerCase().replace(/ё/g, "е").replace(/\s+/gu," ");
  const ext = name => String(name || "").match(/\.[a-z0-9]{1,6}$/i)?.[0] || "";
  const generic = /^(?:студент|практическая|практическаяработа|работа|отчет|документ|задание|вариант|семестр|часть|решение|неизвестно|определен|файл|база|данных|группа|excel|word|access|docx|xlsx|pdf|accdb|txt)$/;
  const token = /\p{L}{3,}/gu;
  const shortFile = (name, i) => "Файл " + (i + 1) + ext(name);

  function number(w, author) {
    const name = clean(author);
    // Не объединять всех неопознанных в одного студента.
    const key = name && name !== "не определен" && !generic.test(name)
      ? JSON.stringify([w.group, name]) : "work:" + w.id;
    if (!people.has(key)) people.set(key, "Студент " + String(people.size + 1).padStart(2, "0"));
    const alias = people.get(key);
    for (const word of name.match(token) || []) {
      if (generic.test(word)) continue;
      personal.set(word, personal.has(word) && personal.get(word) !== alias ? "[имя]" : alias);
    }
    return alias;
  }

  function index() {
    const input = S.state?.works || [];
    if (snapshot === input) return;
    snapshot = input;
    rows = null;
    aliases.clear();
    personal.clear();
    if (!input.length) people.clear();
    // Нумерация по списку всей проверки, а не по отфильтрованным строкам.
    for (const w of input) {
      const authors = w.authors?.length ? w.authors : [w.student];
      const names = authors.map(name => number(w, name));
      aliases.set(w.id, names);
    }
  }

  function label(id) {
    if (!active()) return "";
    index();
    return aliases.get(id)?.join(" и ") || "Студент";
  }

  function redact(text) {
    if (!active() || typeof text !== "string" || !text) return text;
    index();
    return text.replace(token, word => personal.get(clean(word)) || word)
      .replace(/(Студент \d+)(?:[ \t]+\1(?!\d))+/g,"$1");
  }

  // Данные для вывода. Не прогонять через эту функцию пути, ключи для API,
  // имена групп или идентификаторы заданий.
  function mask(value) {
    if (typeof value === "string") return redact(value);
    if (Array.isArray(value)) return value.map(mask);
    if (!value || typeof value !== "object") return value;
    return Object.fromEntries(Object.entries(value).map(([k, v]) =>
      [k, /^(id|work_id|path|src|status|phase|type|kind|fingerprint|version)$/.test(k) ? v : mask(v)]));
  }

  function work(raw) {
    if (!active() || !raw) return raw;
    const student = label(raw.id);
    const w = { ...raw, student, authors: aliases.get(raw.id) || [student],
      name: raw.student_in_roster ? shortFile(raw.name, 0) : student + ext(raw.name), sources: (raw.sources || []).map((s, i) => shortFile(s, i+1)),
      archive_hits: (raw.archive_hits || []).map((x, i) => ({...x, who:"Архивная работа " + (i+1)})),
      file_meta: [], links: [], page_list: [],
      team_twin: (raw.team_twin || []).map(() => "работа напарника") };
    for (const key of ["notes","hidden","text","outcome","scan","variant_notes","excel_findings","excel_ok","free_note"]) {
      if (raw[key] != null) w[key] = mask(raw[key]);
    }
    w.masked_note = raw.free_note !== w.free_note;
    if (raw.plag) w.plag = raw.plag.map(x => ({...x, name: label(x.id)}));
    comments.set(w, raw.outcome?.override_comment || "");
    return w;
  }

  // Держим эти же объекты между снимками: события прогресса меняют их на месте.
  function list() {
    if (!active()) return S.state?.works || [];
    index();
    return rows ||= snapshot.map(work);
  }

  function present(method, result, payload) {
    if (!active() || !result) return result;
    if (method === "work") return work(result);
    if (method === "report_preview") {
      const assignments = new Map(list().map(w => [w.id, w.assignment]));
      return {...result, rows:result.rows.map(r => ({...r,
        file:[label(r.id), assignments.get(r.id)].filter(Boolean).join(" · "),
        comment:redact(r.comment), violation:redact(r.violation)}))};
    }
    if (method === "compare_works") {
      const column = (x, id) => ({...x, student:label(id), name:"Работа", segments:mask(x.segments)});
      return {...result, a:column(result.a,payload.a), b:column(result.b,payload.b)};
    }
    return result;
  }

  async function toggle(on) {
    if (S.run.running) return toast("Дождитесь окончания проверки.", "err");
    const previous = !on ? new Map(list().map(w => [w.id, w.student])) : new Map();
    if (!await saveSettings({blind_review:on})) { go(S.view); return; }
    snapshot = rows = null;
    people.clear(); personal.clear(); aliases.clear();
    revealed = previous;
    S.filters.wQuery = "";
    if (S.qf) S.qf.q = "";
    closeDrawer();
    $("#drawerBody").replaceChildren();
    try { await refresh(); } catch (e) { toast(String(e), "err"); }
    go(S.view);
    if (!on) toast(AppModules.journal() ? "Имена возвращены. Сверьте ведомость перед записью в журнал." : "Имена возвращены. Сверьте ведомость перед выгрузкой.");
  }

  function controls() {
    return `<div class="br-controls">
      <label class="switch"><input id="blindReview" type="checkbox" ${active()?"checked":""}><span class="track"></span>
        <span class="lbl"><b>Без имён</b><small>${active()
          ? "Вместо ФИО показаны номера. Верните ФИО в ведомости и сверьте оценки."
          : "Скрыть ФИО и названия файлов в списке, очереди, разборе и ведомости."}
        Только для экрана: текст самой работы может выдать автора. Данные для модели не меняются.</small></span></label>
      <button class="btn sm" id="freeRubricEdit">Критерии «Без задания» · ${esc(FreeRubric.title())}</button>
    </div>`;
  }

  function withhold(el) {
    el.hidden = true;
    el.disabled = true;
    el.classList.add("br-private");
  }

  function protectPaths(root) {
    if (!active()) return;
    // Оставить путь в обработчике, а не в подписи, подсказке или атрибутах DOM.
    for (const link of $$("[data-view-doc]",root)) {
      const path = link.dataset.viewDoc;
      link.removeAttribute("data-view-doc");
      link.onclick = e => { e.preventDefault(); openDocView(path); };
    }
  }

  function bind(v) {
    protectPaths(v);
    $("#blindReview",v).onchange = e => { e.target.disabled = true; toggle(e.target.checked); };
    $("#freeRubricEdit",v).onclick = FreeRubric.open;
  }

  function guard(v, title) {
    if (!active()) return false;
    v.innerHTML = `<h1 class="page-title">${esc(title)}</h1><p>Здесь видны настоящие имена. Чтобы продолжить, выйдите из режима «Без имён».</p>
      <button class="btn" id="blindShowNames">Вернуть ФИО</button>`;
    $("#blindShowNames",v).onclick = () => toggle(false);
    return true;
  }

  function report(v) {
    if (!active()) return;
    const button = $("#toJournal, #reportGrades",v);
    for (const b of $$(".head-actions button",v)) if (b !== button) withhold(b);
    button.textContent = "Вернуть ФИО и сверить";
    button.title = "Отключить режим «Без имён». Выгрузка не начнётся.";
    button.onclick = () => toggle(false);
    $(".page-lead",v).textContent = "Без имён. Перед выгрузкой и подготовкой отзывов сначала верните ФИО.";
  }

  function reportName(r,w) {
    const alias = !active() && revealed.get(r.id);
    if (!alias || !w) return r.file;
    return [alias, w.student && !r.file.includes(w.student) ? w.student : "", r.file].filter(Boolean).join(" · ");
  }

  function drawer(w) {
    if (!active()) return;
    const body = $("#drawerBody");
    protectPaths(body);
    for (const el of $$("[data-open-path]",body)) el.remove();
    for (const el of $$("#openFile,#fbOpen,#showPrompt,#oralGen,#oralCopy,#oralWord",body)) withhold(el);
    const comment = $("#ovrComment");
    if (comment && comments.get(w) !== comment.value) {
      comment.readOnly = true;
      comment.title = "Верните имена, чтобы изменить исходный комментарий.";
    }
  }

  return {active, label, list, work, redact, present, controls, bind, report, guard, reportName, drawer, withhold,
    comment: (w, el) => el.readOnly && comments.has(w) ? comments.get(w) : el.value};
})();
