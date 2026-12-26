// Разбор папки, предварительный расчёт и откат. Не сохраняем привязки или ФИО в браузере.
const Batch = (() => {
  const BACKUP = "Перед применением сохраним копию. Откат: Настройки → История массовых изменений.";
  const CANCEL = "Изменения не применены";
  const methods = new Set([
    /* @edition checking */
    "moodle_import", "moodle_ws_fetch", "rubric_set",
    /* @end */
    /* @edition journal */
    "journal_calcs", "journal_fill", "journal_assign_subject",
    /* @end */
    /* @edition full */
    "moodle_import_grades", "moodle_ws_grades",
    /* @end */
  ]);
  const gradingKeys = ["penalties", "rules", "caps", "half_grades", "journal_opts", "attestation_rules"];
  function reviews(method, p) {
    /* @edition journal */
    if (method === "journal_import_xlsx") return p.dry === false;
    /* @end */
    if (method === "journal_roster") return p.names?.length > 0;
    if (method === "journal_variants") return p.merge === false || Object.keys(p.variants || {}).length > 1;
    /* @edition checking */
    if (method === "set_deadline") return p.ids?.length > 1;
    /* @end */
    if (method !== "set_settings") return methods.has(method);
    const patch = p.settings || {};
    const keys = Object.keys(patch);
    if (!keys.length || !keys.every(k => gradingKeys.includes(k))) return false;
    if (!patch.journal_opts) return true;
    const current = settings()?.journal_opts || {};
    return ["viol_debt", "viol_debt_grade", "att_excused", "tests_min2", "text_rules"].some(k =>
      k in patch.journal_opts && JSON.stringify(current[k]) !== JSON.stringify(patch.journal_opts[k]));
  }

  async function restore(id, label) {
    if (S.run.running) { toast("Откат массовой операции доступен после окончания проверки.", "err"); return; }
    if (!await askConfirm(`Отменить «${label}»? Если после операции затронутые данные изменились, приложение остановит откат.`, {title:"Откат операции", ok:"Отменить операцию", cancel:"Оставить"})) return;
    try {
      S.state = await api("operation_restore", {id});
      S.journal = null;
      S.repGroups = null;
      S.sel.clear();
      updateRail();
      closeDrawer();
      go(S.view);
      toast("Операция отменена: " + S.state.undone);
    } catch (e) { toast(String(e), "err"); }
  }

  async function history() {
    const box = $("#batchHistory");
    if (!box) return;
    try {
      const {list} = await api("operation_history");
      box.innerHTML = list.length ? list.map((item, i) =>
        `<div class="bk-row"><div><b>${esc(item.title)}</b><div class="small">${esc(fmtWhen(item.at))}</div>
          ${item.can_restore ? "" : `<div class="small muted">${esc(item.reason)}</div>`}</div>
          <button type="button" class="btn sm" data-op-index="${i}" ${item.can_restore && !S.run.running ? "" : "disabled"} title="${S.run.running?"После окончания проверки":""}">Откатить</button></div>`
      ).join("") : '<div class="small muted">Нет сохранённых операций.</div>';
      $$("[data-op-index]", box).forEach(button => button.onclick = () => {
        const item = list[+button.dataset.opIndex];
        return restore(item.id, item.title);
      });
    } catch (e) { box.textContent = String(e); }
  }

  async function commit(target, params, plan) {
    const result = await api("operation_apply", {target, params, revision:plan.revision});
    if (result.operation_id) {
      const id = result.operation_id;
      const label = plan.title || "Импорт работ";
      toast("Копия перед изменением сохранена", "ok", {label:"Откатить", run:() => restore(id, label)});
      history();
    }
    return target === "set_settings" && result.operation_id ? result.settings : result;
  }

  const journalRuns = new Set();
  async function run(target, params) {
    const journal = false
      /* @edition journal */
      || target.startsWith("journal_")
      /* @end */
      /* @edition full */
      || target === "moodle_import_grades" || target === "moodle_ws_grades"
      /* @end */
      ;
    if (journal && journalRuns.has(target)) throw CANCEL;
    if (journal) journalRuns.add(target);
    const key = Symbol(target);
    const phase = async (label, work) => {
      if (journal) pendingAction(key, label);
      try { return await work(); }
      finally { if (journal) pendingAction(key); }
    };
    try {
      const plan = await phase("Готовлю предварительный расчёт журнала…", () => api("operation_preview", {target, params}));
      if (!plan.no_grades && !await askConfirm([...plan.lines, "", BACKUP].join("\n"),
        {title:plan.title, ok:"Применить", cancel:"Отмена"})) throw CANCEL;
      return await phase("Сохраняю изменения журнала…", () => commit(target, params, plan));
    } finally { if (journal) journalRuns.delete(target); }
  }

  /* @edition checking */
  async function intake(params) {
    const plan = await withPendingAction(Symbol(), "Разбираю файлы и определяю, кому они принадлежат…", () => api("intake_plan", {
      ...params, review_authors: !S.run.running && !window.BlindReview?.active()
    }));
    if (plan.single) return withPendingAction(Symbol(), "Читаю и добавляю работу…", () => api("add_paths", params));
    if (window.BlindReview?.active()) throw "В разборе папки видны ФИО. Перед импортом выйдите из слепого режима.";
    if (S.run.running) throw "Для разбора папки приостановите проверку. Один файл можно добавить прямо в очередь.";
    const rows = plan.rows.map((row,i) => ({...row, i, include:true, marked:false}));
    const md = simpleModal("Разбор перед импортом", `
      <div class="batch-info">Проверьте группу и ФИО в каждой строке. Соавтор получит ту же оценку и отдельный отзыв, только если вы выберете его из списка. Чтобы связать файлы, отметьте их слева. Щёлкните по полю, чтобы исправить привязку.</div>
      <div class="batch-toolbar">
        <label><input type="checkbox" id="batchUncertain"> Только сомнительные (${rows.filter(r=>r.warnings.length).length})</label>
        <button class="btn sm" id="batchLink" disabled>Связать в одну работу</button>
        <button class="btn sm" id="batchSplit" disabled>Разделить</button>
        <button class="btn sm ghost" id="batchExclude" disabled>Пропустить / вернуть</button>
      </div>
      <div class="batch-scroll">
        <table class="batch-grid">
        <thead><tr><th><input type="checkbox" id="batchAll" aria-label="Отметить видимые файлы"></th><th>Файл</th><th>Группа</th><th>Студент</th><th>Семестр</th><th>Задание</th></tr></thead>
        <tbody id="batchFiles"></tbody>
        </table>
        <div id="batchEmpty" hidden>Нет файлов для показа.</div>
      </div>
      <div id="batchRosters"></div>
      ${plan.skipped.length ? `<details><summary>Не добавятся (${plan.skipped.length})</summary>${plan.skipped.map(x=>`<div class="small">${esc(x)}</div>`).join("")}</details>` : ""}
      <div class="small batch-info">${esc(BACKUP)} Исходники останутся на диске. Совпадения между работами пересчитаются.</div>
    `, {width:1200, foot:`<span id="batchCount" aria-live="polite"></span><span style="flex:1"></span>
      <button class="btn ghost" id="batchCancel">Отмена</button><button class="btn primary" id="batchApply">Импортировать</button>`});
    const q = selector => $(selector,md.el);
    md.el.classList.add("batch-veil");
    const rosters = Object.entries(plan.rosters);
    const listId = group => "batchRoster" + rosters.findIndex(([name]) => name === group);
    q("#batchRosters").innerHTML = rosters.map(([g,names]) => `<datalist id="${listId(g)}">${names.map(n => `<option value="${esc(n)}"></option>`).join("")}</datalist>`).join("");
    const partnerOptions = r => '<option value="">Без соавтора</option>' +
      (rosters.find(([g]) => g === r.group)?.[1] || []).filter(n => n !== r.student.trim())
        .map(n => `<option value="${esc(n)}" ${r.partner === n ? "selected" : ""}>${esc(n)}</option>`).join("");
    const marked = () => rows.filter(r=>r.marked);
    const same = r => rows.filter(x=>x.bundle===r.bundle);
    const shown = r => !q("#batchUncertain").checked || r.warnings.length;
    const included = () => rows.filter(r=>r.include);
    function status() {
      const sel = marked(), active = included();
      q("#batchLink").disabled = sel.length < 2 || sel.some(x=>!x.include);
      q("#batchSplit").disabled = !sel.some(x=>same(x).length>1);
      q("#batchExclude").disabled = !sel.length;
      q("#batchApply").disabled = !active.length || active.some(x=>!x.student.trim() || !x.group.trim() || !x.code);
      q("#batchCount").textContent = `Файлов: ${active.length} из ${rows.length} · Работ: ${new Set(active.map(r=>r.bundle)).size} · Отмечено: ${sel.length}`;
      q("#batchAll").checked = rows.some(shown) && rows.filter(shown).every(x=>x.marked);
    }
    function render() {
      const bundles = new Map();
      for (const r of included()) bundles.set(r.bundle,(bundles.get(r.bundle)||0)+1);
      const draw = rows.filter(shown);
      q("#batchEmpty").hidden = !!draw.length;
      q("#batchFiles").innerHTML = draw.map(r=>`<tr data-bi="${r.i}" class="${!r.include?"batch-off":r.warnings.length?"batch-warn":""}">
        <td><input type="checkbox" data-b="marked" aria-label="Отметить ${esc(r.name)}" ${r.marked?"checked":""}></td>
        <td title="${esc(r.path)}"><b>${esc(r.name)}</b><small>${r.include ? (bundles.get(r.bundle)>1?`Комплект №${r.bundle+1} · ${bundles.get(r.bundle)} файла`:"Отдельная работа") : "Будет пропущен"}</small>
          ${r.warnings.length ? `<small class="batch-check">${esc(r.warnings.join(" · "))}</small>` : ""}</td>
        <td><input class="input sm" data-b="group" aria-label="Группа" value="${esc(r.group)}" maxlength="160"></td>
        <td><input class="input sm" data-b="student" aria-label="Студент" value="${esc(r.student)}" list="${listId(r.group)}" maxlength="240">
          <select class="select input sm" data-b="partner" aria-label="Соавтор" ${!plan.rosters[r.group]?.length ? "hidden" : ""}>${partnerOptions(r)}</select></td>
        <td><select class="select input sm" data-b="semester" aria-label="Семестр">${termOptions(r.semester)}</select></td>
        <td><select class="select input sm" data-b="code" aria-label="Задание">${options(r)}</select></td>
      </tr>`).join("");
      status();
    }
    function options(r) {
      return (r.code ? "" : '<option value="" selected disabled>Укажите задание</option>') +
        freeOption(r.code==="__free") + setsInSemester(r.semester).map(s =>
          `<option value="${esc(s.id)}" ${s.id===r.code?"selected":""}>${esc(s.code)}${s.scope?" · "+esc(s.scope):""}</option>`).join("");
    }
    q("#batchFiles").oninput = e => {
      const k=e.target.dataset.b;
      if (!k) return;
      const r = rows[+e.target.closest("[data-bi]").dataset.bi];
      if (k==="marked") r.marked=e.target.checked;
      else for (const x of same(r)) {
        x[k]=e.target.value;
        if (k==="group" || k==="student") x.partner="";
        if (k==="student" || k==="partner") x.confirmed=true;
        if (k==="semester" && x.code!=="__free") x.code="";
        const tr=q(`[data-bi="${x.i}"]`);
        if (!tr) continue;
        if (x!==r) $(`[data-b="${k}"]`,tr).value=x[k];
        if (k==="group") $('[data-b="student"]',tr).setAttribute("list",listId(x.group));
        if (k==="group" || k==="student") {
          const partner = $('[data-b="partner"]',tr);
          partner.hidden = !plan.rosters[x.group]?.length;
          partner.innerHTML = partnerOptions(x);
        }
        if (k==="semester") $('[data-b="code"]',tr).innerHTML=options(x);
      }
      status();
    };
    q("#batchAll").onchange = e => { for(const r of rows.filter(shown)) r.marked=e.target.checked; render(); };
    q("#batchUncertain").onchange = () => { rows.forEach(r=>r.marked=false);render(); };
    q("#batchLink").onclick = async () => {
      const sel=marked(), main=sel[0];
      if (sel.filter(x=>x.kind==="access").length>1) {toast("В одном комплекте может быть только одна база Access.","err");return;}
      if (sel.some(r=>r.semester!==main.semester || r.group!==main.group)) {
        toast("Сначала укажите для выбранных файлов одну группу и семестр.","err");return;
      }
      if (sel.some(r=>r.student!==main.student || r.partner!==main.partner || r.code!==main.code) && !await askConfirm(
        `Присвоить выбранным файлам привязку первой строки: ${[main.student,main.partner].filter(Boolean).join(" и ")}, ${main.code==="__free"?"Без задания":main.code}?`,
        {ok:"Связать",title:"Привязки отличаются"})) return;
      const bundle = Math.max(...rows.map(r=>r.bundle))+1;
      for (const r of sel) Object.assign(r,{student:main.student,partner:main.partner,code:main.code,bundle,confirmed:true,marked:false});
      render();
    };
    q("#batchSplit").onclick = () => {
      let next=Math.max(...rows.map(r=>r.bundle))+1;
      for (const r of marked()) {r.bundle=next++;r.marked=false;}
      render();
    };
    q("#batchExclude").onclick = () => {
      const skip=marked().some(r=>r.include);
      for (const r of marked()) {r.include=!skip;r.marked=false;}
      render();
    };
    render();
    return new Promise((resolve,reject) => {
      let busy=false;
      const close=()=>{if(!busy){ md.close();resolve(null); }};
      q("#batchCancel").onclick=q("[data-close]").onclick=close;
      md.el.onclick=e=>{if(e.target===md.el)close();};
      // simpleModal закрывается по Escape, блокировка хранилища снимает окно с экрана.
      const watcher=new MutationObserver(()=>{if (!md.el.isConnected){watcher.disconnect();resolve(null);}});
      watcher.observe(document.body,{childList:true});
      q("#batchApply").onclick = async () => {
        if (busy) return;
        busy=true;
        watcher.disconnect();
        const selected=included().map(({path,bundle,student,partner,group,semester,code,hash})=>
          ({path,bundle,student:student.trim(),partner:partner || "",group:group.trim(),semester,code,hash,confirmed:true}));
        md.close();
        try { resolve(await withPendingAction(Symbol(), "Добавляю выбранные работы…", () => commit("import_planned",{paths:params.paths,free_note:params.free_note,rows:selected},plan))); }
        catch (e) {reject(e);}
      };
    });
  }
  /* @end */
  return { reviews, run, history, CANCEL,
    /* @edition checking */
    intake,
    /* @end */
  };
})();
