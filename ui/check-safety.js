"use strict";

// Маршрут рассчитывает ядро по тем же настройкам, что реально применятся
// при запуске. Чтение плана не обращается к модели или к ссылкам работы.
const CheckSafety = (() => {
  const request = (action, params) => api("check_privacy", { ...params, action });
  const imageLabel = p => !p.images ? "Без отправки изображений"
    : !p.image_access ? "Исходные изображения не отправятся"
    : p.routes[0].masked ? "Разрешены изображения без маскировки" : "Изображения для основной модели";
  function title(p) {
    if (p.routes.some(r => r.cloud_hint)) return "Модель с пометкой cloud";
    if (p.routes.some(r => r.place === "external")) {
      return p.routes.some(r => r.place !== "external") ? "Локально и в облаке" : "Облако или внешний сервер";
    }
    if (p.off_device) return "Локальная сеть";
    return "На этом компьютере";
  }
  function hint(p) {
    return [title(p), p.routes.map(r=>r.model).join(" → "), p.files.length + " раб.", p.masked ? (p.routes.every(r => r.masked) ? "маскировка текста" : "маскировка только для части моделей") : "текст без маскировки",
      p.images && imageLabel(p), p.links && "открытие ссылок", p.plugin && "MCP-плагин"].filter(Boolean).join(" · ");
  }
  function routeLabel(p,r,i) {
    const role = i === 0 ? "Основная" : "Перепроверка" + (p.only_disputed ? " только спорных" : "");
    const where = { device: "этот компьютер", lan: "локальная сеть", external: "внешний сервер" }[r.place];
    return '<li><b>' + role + ' · ' + esc(r.model) + '</b><div>' + esc(r.address) + ' (' + where + ') · ' +
      (r.masked ? 'текст с маскировкой' : 'текст как есть') +
      (i === 0 && p.images ? ' · ' + imageLabel(p) : ' · только текст') +
      (r.cloud_hint ? '<br>Модель может передавать данные дальше в облако.' : '') + '</div></li>';
  }
  function fileLabel(p, f) {
    const alias = window.BlindReview?.label(f.id) || "";
    const blind = !!window.BlindReview?.active();
    const names = blind ? (alias || "Работа без имени") + " · " +
      f.names.map(n => (/\.[a-z\d]{1,6}$/i.exec(n)?.[0] || "файл")).join(", ") : f.names.join(" + ");
    const extra = [f.free ? "Без задания" : "С заданием", f.pages && "изображений: " + f.pages,
      f.links && "ссылок: " + f.links, f.plugin && "возможен MCP"].filter(Boolean);
    const masked = !blind && f.masked_names && (f.masked_names.join(" + ") + (f.masked_group ? " · " + f.masked_group : ""));
    return '<li><b>' + esc(names) + '</b><div>' + extra.join(" · ") +
      (masked ? '<br>После маскировки: ' + esc(masked) : '') + '</div></li>';
  }
  function explain(p, confirm) {
    const blind = window.BlindReview?.active();
    const foot = '<button type="button" class="btn ghost lock-ok" data-safety-cancel>' + (confirm ? "Отмена" : "Закрыть") +
      '</button>' + (confirm ? '<button type="button" class="btn primary lock-ok" data-safety-go>' +
      (p.action === "enqueue" ? "Добавить в очередь" : p.action === "resume_check" ? "Продолжить проверку" :
      p.action === "trial_start" ? "Начать пробный прогон" : "Начать проверку") + '</button>' : '');
    const lines = [
      "Приложение читает файлы локально. Модели могут получить извлечённый текст, таблицы и формулы, имена файлов, группу, вариант, результаты автопроверок и критерии. Документы целиком как вложения не передаются.",
      p.files.some(f => !f.free) && "Для работ с заданием передаются также условие, эталон, ловушки и примеры правок, если они есть.",
      p.files.some(f => f.free) && "В свободной проверке вместо эталона и ловушек передаётся пожелание преподавателя, если указано.",
      p.masked && "На маршрутах с маскировкой найденные ФИО, телефоны и почта заменяются метками. Маскировка не гарантирует удаление всех личных данных. Имена файлов и группа тоже могут содержать личные данные.",
      blind && "Режим без имён скрывает имена только в интерфейсе. На передачу данных влияют настройки каждой модели.",
      p.images && "Фото и сканы может получить только основная модель. Текст из распознавания, в том числе из кэша, может попасть и к проверяющим." +
        (p.image_access ? " Изображения не обезличиваются." : " Новые изображения без разрешения не отправятся."),
      p.links && "Приложение может обращаться к сайтам по ссылкам из работ, включая найденные при распознавании. Сайт видит исходный адрес без маскировки. Содержимое ссылок может попасть в запрос модели.",
      p.plugin && "Предметная проверка может передать текст или схему базы и эталон локальному MCP-плагину без маскировки. Дальнейшие обращения плагина приложение не контролирует.",
      p.agent && "Если инструменты недоступны, прямой запрос пойдёт к той же модели. Автоматического перехода на другую модель нет.",
      p.ignored && ("Не участвуют повторяющиеся или ненастроенные проверяющие: " + p.ignored + "."),
      "Указаны возможные адресаты. Если подходит сохранённый результат, запрос не нужен. Серверы могут пересылать запросы дальше."
    ].filter(Boolean);
    const body = '<div class="safety-details"><b>' + esc(hint(p)) + '</b><ul>' +
      p.routes.map((r,i) => routeLabel(p,r,i)).join("") + '</ul>' +
      lines.map(line => "<p>" + esc(line) + "</p>").join("") +
      '<h3>Состав проверки</h3><ol>' + p.files.map(f => fileLabel(p,f)).join("") + '</ol></div>';
    return new Promise(resolve => {
      const md = simpleModal("Конфиденциальность перед проверкой",body,{ width:760, foot });
      let closed = false;
      const close = answer => {
        if (closed) return;
        closed = true;
        document.removeEventListener("keydown", cancel, true);
        md.close();
        resolve(answer);
      };
      const cancel = e => { if (e.key === "Escape") close(false); };
      document.addEventListener("keydown", cancel, true);
      md.el.onclick = e => { if (e.target === md.el) close(false); };
      $("[data-close]",md.el).onclick = () => close(false);
      const back = $("[data-safety-cancel]",md.el);
      back.onclick = () => close(false);
      back.focus();
      const yes = $("[data-safety-go]",md.el);
      if (yes) yes.onclick = () => close(true);
    });
  }

  async function show(root, action, params = {}) {
    const panel = document.createElement("div");
    panel.className = "safety-strip small";
    panel.textContent = "Определяю маршрут проверки…";
    panel.setAttribute("role","status");
    root.appendChild(panel);
    try {
      const p = await request(action, params);
      if (!panel.isConnected) return;
      panel.dataset.proof = p.proof;
      panel.classList.toggle("attention",p.confirm);
      panel.innerHTML = '<b>' + esc(hint(p)) + '</b><button type="button" class="btn sm ghost lock-ok">Файлы и конфиденциальность</button>';
      $("button",panel).onclick = () => withPendingAction("check-privacy", "Загружаю сведения о конфиденциальности…", async () => {
        try {
          const details = await request(action,params);
          if (!panel.isConnected) return;
          pendingAction("check-privacy", "");
          await explain(details, false);
        } catch(e) { toast(String(e),"err"); }
      });
    } catch (e) {
      panel.textContent = String(e);
    }
  }

  // Один щелчок для полностью локальной проверки с уже видимым планом.
  // Внешний адресат, добавление, выбор вне шага 4 и изменение плана
  // требуют просмотра до API запуска. Ничего не включаем в настройках.
  async function launch(action, params, showStage) {
    const p = await request(action,params);
    const shown = $("#runBtnWrap .safety-strip")?.dataset.proof === p.proof;
    if (p.confirm || !shown) {
      showStage?.(""); // теперь виден диалог, но повторный запуск ещё запрещён
      if (!await explain(p,true)) return null;
    }
    showStage?.("Запускаю проверку…");
    return api(action, { ...params, privacy_proof:p.proof });
  }

  function recovery(root, paused) {
    const ck = S.state?.checkpoint;
    if (!paused.length && !ck) return false;
    const run_id = S.run.id;
    const first = paused[0];
    const label = first ? window.BlindReview?.label(first) || works().find(w=>w.id===first)?.name || "" : "";
    /* @edition full */
    const finish = !paused.length && !ck?.missing && ck?.completed && settings().journal_auto && !settings().blind_review;
    /* @end */
    const title = ck?.missing ? "Не все файлы очереди восстановлены." :
      !paused.length ? "Проверка прервалась при сохранении." :
      ({ network:"Потеряна связь с моделью.", storage:"Не удалось сохранить очередь.", worker:"Проверка прервана.",
        active:"Найдена незавершённая проверка." })[ck?.reason] || "Проверка на паузе.";
    const note = ck?.missing ? "Верните исходные файлы и перезапустите приложение или сбросьте очередь." :
      paused.length ? ("Уже готовы: " + (ck?.completed || 0) + ". Осталось: " + paused.length + ". Продолжить с " +
        (label ? "«" + label + "»" : "первой незавершённой работы") + ".") :
      /* @edition full */
      finish ? "Все оценки сохранены. Завершите запись в журнал без повторной проверки." :
      /* @end */
        "Сохранённые оценки доступны в ведомости. Очередь можно сбросить.";
    root.innerHTML = '<div class="paused-box"><b>' + esc(title) + '</b><div class="safety-message">' +
      esc(note) + '</div><div class="safety-actions">' +
      (!ck?.missing && paused.length ? '<button class="run-btn" id="runResume">Продолжить проверку</button>' : '') +
      /* @edition full */
      (finish ? '<button class="btn primary" id="runFinish">Завершить запись в журнал</button>' : '') +
      /* @end */
      '<button class="btn ghost" id="runDiscard">Сбросить очередь</button></div></div>';
    if ($("#runResume",root)) {
      $("#runResume",root).onclick = resumeCheck;
      show(root,"resume_check",{run_id});
    }
    async function clear(method) {
      try {
        S.state = await api(method, {run_id});
        renderRunBtn();
        if (VIEWS[S.view]) VIEWS[S.view]($("#view"));
      } catch(e) { toast(String(e),"err"); }
    }
    /* @edition full */
    $("#runFinish",root)?.addEventListener("click", () => clear("finish_checkpoint"));
    /* @end */
    $("#runDiscard",root).onclick = async () => {
      if (await askConfirm("Забыть сохранённую очередь? Готовые оценки останутся в ведомости. Ничего не будет запущено автоматически.", {ok:"Сбросить"})) {
        await clear("pause_discard");
      }
    };
    return true;
  }
  return { show, launch, recovery };
})();
