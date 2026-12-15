"use strict";

// Один профиль данных для всех модулей. «Проверка» использует общие списки
// студентов и варианты, но не показывает и не заполняет журнал оценок.
const AppModules = (() => {
  const options = {
    full: ["Полная версия", "Проверка работ и журнал группы. Оценки из ведомости можно перенести в журнал."],
    journal: ["Только журнал", "Группы, оценки, посещаемость, аттестация и выгрузка. Подключать нейросеть не нужно."],
    checking: ["Только проверка", "Задания, списки студентов, проверка и ведомость. Оценки выгружаются в файл без записи в журнал."]
  };
  const current = () => settings().app_mode || "full";
  const checking = () => current() !== "journal";
  const journal = () => current() !== "checking";
  const full = () => current() === "full";
  const allowed = view => view === "journal" ? journal() : checking();
  function home() {
    if (!checking()) return "journal";
    const st = S.state;
    if (!st.tasks.length && !st.works.some(w => w.free_check)) return "tasks";
    return !st.works.length ? "works" : !activeProvider()?.model ? "model" : "check";
  }
  function rail() {
    const mode = current();
    if (document.body.dataset.appMode === mode) return;
    document.body.dataset.appMode = mode;
    let number = 0;
    for (const step of $$("#steps .step")) {
      step.hidden = !allowed(step.dataset.view);
      if (!step.hidden) $(".step-n", step).textContent = ++number;
    }
    $("#steps").setAttribute("aria-label", checking() ? "Шаги" : "Журнал");
    $("#modelPill").hidden = $(".rail .ai-note").hidden = !checking();
    $("#brandSub").textContent = full() ? "проверка студенческих работ" : options[mode][0];
    moveRibbon();
  }
  function section() {
    return `<div class="set-sec" id="sModules"><h3>Модули</h3>
      <label class="field"><span>Режим работы</span>
      <select class="select input" id="sMode">${Object.entries(options).map(([id, [name]]) =>
        `<option value="${id}" ${current() === id ? "selected" : ""}>${name}</option>`).join("")}</select></label>
      <p class="small" id="sModeHint" aria-live="polite"></p>
      <p class="small muted">Смена режима не удаляет данные и настройки. Вернуться можно здесь же, без переустановки.</p>
      <button class="btn primary" id="sModeApply" disabled>Применить</button>
    </div>`;
  }
  function bind() {
    const select = $("#sMode"), button = $("#sModeApply"), hint = $("#sModeHint");
    const update = () => {
      button.disabled = select.value === current();
      hint.textContent = options[select.value][1];
    };
    select.onchange = update;
    update();
    button.onclick = async () => {
      if (select.value === current()) return;
      if (subjectInstalling) return toast("Дождитесь установки предметных модулей.", "err");
      select.disabled = button.disabled = true;
      try {
        const mode = select.value;
        S.state.settings = await api("set_app_mode", {app_mode:mode});
        closeDrawer();
        $("#drawerBody").replaceChildren();
        $("#dropVeil").classList.remove("on");
        S.journal = S.repGroups = null;
        S.reminders = [];
        updateRail();
        go(allowed(S.view) ? S.view : home());
        if (checking()) extractPdfs();
        toast(`Режим: ${options[mode][0]}`);
      } catch (e) {
        select.disabled = false;
        update();
        toast(String(e), "err");
      }
    };
  }
  async function roster() {
    if (BlindReview.active()) return toast("Сначала верните ФИО в разделе «Работы студентов».");
    try {
      const groups = groupsList().map(g => g.name).filter(Boolean);
      const group = groups.length ? await askChoice("Список студентов и варианты",
        [["new", "Новая группа"], ...groups.map((name,i) => [String(i), name])]) : "new";
      if (!group) return;
      await loadJournal();
      editRoster(group === "new" ? "" : groups[Number(group)]);
    } catch (e) { toast(String(e), "err"); }
  }
  return { checking, journal, full, allowed, home, rail, section, bind, roster };
})();
