/* Справочник и проверка допустимых настроек живут в ядре. Здесь меняются
 * только веса и пороги следующей проверки, а не уже сохранённые результаты. */
"use strict";

window.FreeRubric = (() => {
  const title = () => {
    const mode = settings().free_rubric?.mode;
    return mode === "auto" ? "по файлу" : S.state?.free_templates?.find(t => t.kind === mode)?.title || "без весов";
  };
  const n = (value, label, attrs) => `<input type="number" min="1" max="100" step="1" class="input sm" required
    aria-label="${esc(label)}" ${attrs} value="${esc(value)}">`;

  function open() {
    const templates = S.state.free_templates || [];
    if (!templates.length) return toast("Шаблоны недоступны. Обновите приложение.", "err");
    const cfg = JSON.parse(JSON.stringify(settings().free_rubric));
    const md = simpleModal("Критерии «Без задания»", `
      <label class="field"><span>Для следующих свободных проверок</span>
      <select class="select input" id="frMode">
        <option value="off">Без весов · общая оценка</option>
        <option value="auto">По типу файла</option>
        ${templates.map(t=>`<option value="${esc(t.kind)}">Всегда: ${esc(t.title)}</option>`).join("")}
      </select></label>
      <p class="small muted" id="frInfo"></p>
      <div id="frEditors"></div>
      <p class="small" role="status" id="frValidation"></p>
      <p class="small muted">В каждом критерии 4 признака. За один недостаток снимается ¼ веса, повтор не штрафуется дважды. При неполном ответе рубрика не определяет оценку: проверьте предложение модели. Оценки прошлых проверок не пересчитываются.</p>`,
      {width:750,foot:'<button class="btn ghost" id="frReset">Вернуть стандартные веса и пороги</button><button class="btn primary" id="frSave">Сохранить</button>'});
    const $m = s => $(s,md.el), mode = $m("#frMode"), save = $m("#frSave"), editors = $m("#frEditors");
    mode.value = cfg.mode;
    const visible = () => templates.filter(t=>mode.value === "auto" || mode.value === t.kind);
    const validate = () => {
      const issues = [];
      for (const t of visible()) {
        const panel = $(`[data-fr-panel="${t.kind}"]`,editors);
        const weights = $$("[data-fr-weight]",panel).map(el=>el.valueAsNumber);
        const total = weights.reduce((sum,w)=>sum+w,0);
        $("[data-fr-total]",panel).textContent = Number.isFinite(total) ? total + " / 100 %" : "— / 100 %";
        $$("[data-fr-cost]",panel).forEach((el,i)=>el.textContent = Number.isFinite(weights[i]) ? "−" + fmtG(weights[i]/4) : "—");
        const scale = Object.fromEntries($$("[data-fr-scale]",panel).map(el=>[el.dataset.frScale, el.valueAsNumber]));
        const valid = value => Number.isInteger(value) && value>=1 && value<=100;
        if (!weights.every(valid) || total !== 100) issues.push(t.title+": задайте положительные целые веса с суммой 100 %.");
        else if (!Object.values(scale).every(valid) || scale[3]>=scale[4] || scale[4]>=scale[5]) issues.push(t.title+": пороги для «3», «4» и «5» должны возрастать от 1 до 100 %.");
        else cfg[t.kind] = {weights, scale};
      }
      $m("#frValidation").textContent = issues.join(" ");
      save.disabled = !!issues.length;
      return !issues.length;
    };
    const draw = () => {
      $m("#frInfo").textContent = mode.value === "auto"
        ? "Для Excel и баз Access подбирается свой шаблон. В комплекте используется первый файл Excel или Access, начиная с основного. Для остальных работ применяется «Отчёт»."
        : mode.value === "off" ? "Выберите шаблон или автоматический подбор, чтобы оценивать по баллам." : "Один шаблон для любых файлов без привязки к заданию.";
      editors.innerHTML = visible().map(t => {
        const spec = cfg[t.kind];
        return `<section data-fr-panel="${t.kind}" class="fr-panel">
          <h3 class="sec">${esc(t.title)} <span class="count" data-fr-total></span></h3>
          <div class="fr-row small muted"><span>Критерий</span><span>Вес, %</span><span>За ошибку</span></div>
          ${t.items.map((row,i)=>`<div class="fr-row">
            <div><strong>${esc(row.name)}</strong><small class="muted">${esc(row.desc)}</small></div>
            ${n(spec.weights[i],t.title+" · "+row.name+" · вес",'data-fr-weight="'+i+'"')}<span data-fr-cost></span>
          </div>`).join("")}
          <div class="fr-scale"><b>Пороги, %</b>${[3,4,5].map(g=>`<label>«${g}» от ${n(spec.scale[g],t.title+" · порог "+g,'data-fr-scale="'+g+'"')}</label>`).join("")}</div>
          <small class="muted">Ниже порога «3» ставится «2».${settings().half_grades!==false ? " С середины интервалов между порогами добавляется полбалла." : ""}</small>
        </section>`;
      }).join("");
      $m("#frReset").disabled = mode.value === "off";
      validate();
    };
    mode.onchange = draw;
    editors.oninput = validate;
    $m("#frReset").onclick = () => {
      for (const t of visible()) cfg[t.kind] = {weights:t.items.map(c=>c.max), scale:{...t.scale}};
      draw();
    };
    save.onclick = async () => {
      if (!validate()) return;
      save.disabled = true;
      cfg.mode = mode.value;
      if (!await saveSettings({free_rubric:cfg})) { save.disabled = false; return; }
      md.close();
      try { await refresh(); go(S.view); toast("Критерии сохранены для следующих проверок"); }
      catch (err) { toast(String(err),"err"); }
    };
    draw();
  }

  function result(llm, w) {
    const t = llm.free_rubric;
    if (!t?.scale || !Array.isArray(t.items)) return "";
    const scale = [3,4,5].map(g=>"«"+g+"» от "+t.scale[g]+" %").join(", ");
    const changed = w.free_rubric?.version !== t.version;
    return `<div class="small muted">Шаблон «${esc(t.title)}» · версия ${esc(t.version)} · ${esc(scale)}.
      ${changed?"Сейчас выбран другой шаблон или изменены веса. Показаны правила на момент проверки.":""}
      <details class="fr-rules"><summary>За что снимаются баллы</summary>${t.items.map(c=>`<p><b>${esc(c.name)} · −${fmtG(c.max/4)}</b> за один недостаток. ${esc(c.desc)}</p>`).join("")}</details></div>`;
  }
  return {open, title, result};
})();
