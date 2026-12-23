/* Срез по критериям и расчёт итога берём из ядра, а не угадываем
 * из текста отзывов. Персональные PDF собираются только на этом устройстве. */
"use strict";
window.JournalInsights = (() => {
  function matrix(out, data) {
    const { rows, total, codes } = data;
    const line = (student, i) => `<tr><th scope="row">${esc(student.name)}</th>${student.cells.map((cell, k) =>
      `<td><button class="ji-detail" data-comp="${k}" data-person="${i}"
         title="${esc(student.name)} · ${esc(codes[k])}: показать основания">
        ${!cell || cell.archived ? `—<small>${cell?.archived ? "архив" : "нет данных"}</small>` :
          `<b>${fmtG(cell.pct)} %</b><small>${fmtG(cell.points)} из ${fmtG(cell.max)}</small>`}</button></td>`
    ).join("")}</tr>`;
    out.innerHTML = `<p class="small muted">Нажмите на код или результат, чтобы увидеть работы и критерии. Процент — сумма набранных баллов от суммы максимумов. Прочерк не означает «не освоено».</p>
      <div class="fg-scroll ji-matrix"><table class="tp-table"><thead><tr><th>Студент</th>${codes.map((code, k) =>
        `<th scope="col"><button class="ji-detail" data-comp="${k}" title="Работы и критерии по группе">${esc(code)}</button></th>`
      ).join("")}</tr></thead><tbody>${rows.map(line).join("")}</tbody><tfoot>${line(total, -1)}</tfoot></table></div>
      <section class="ji-support" hidden tabindex="-1"></section>`;
    const panel = $(".ji-support", out);
    out.onclick = e => {
      const button = e.target.closest("[data-comp]");
      if (!button) return;
      const k = +button.dataset.comp, student = rows[+button.dataset.person];
      const details = (student ? [student] : rows).flatMap(s => (s.evidence || [])
        .filter(x => x.code === codes[k]).map(x => ({ ...x, author:s.name })));
      const direct = details.filter(x => x.criterion?.trim());
      const shown = student || total, cell = shown.cells[k];
      const summary = direct.length && cell && !cell.archived
        ? `${fmtG(cell.points)} из ${fmtG(cell.max)} баллов · ${fmtG(cell.pct)} % · критериев с оценкой: ${direct.length}`
        : "Недостаточно данных: нет оценённых критериев с этим кодом.";
      const supporting = x => x.criterion?.trim() ? esc(x.criterion) :
        (x.max != null ? "Архив: критерий не сохранён. Не входит в подтверждённые баллы." :
          "Код указан в РПД, но баллов по критерию нет.");
      panel.innerHTML = `<h3>${esc(codes[k])} · ${esc(shown.name)}</h3><p>${summary}</p>
        ${details.length ? `<div class="ji-scroll"><table class="tp-table">
          <thead><tr>${student ? "" : "<th>Студент</th>"}<th>Работа</th><th>Критерий</th><th>Баллы</th></tr></thead>
          <tbody>${details.map(x=>`<tr>${student ? "" : `<td>${esc(x.author)}</td>`}
            <td>${esc(x.work)}</td><td>${supporting(x)}</td>
            <td>${x.criterion?.trim() ? `${fmtG(x.points)} / ${fmtG(x.max)}` : "—"}</td></tr>`).join("")}</tbody></table></div>` : ""}
        <p class="small muted">Ноль баллов за отдельный критерий не определяет освоение всей компетенции. Общая оценка за работу не заменяет оценку критерия.</p>`;
      panel.hidden = false;
      panel.focus({preventScroll:true});
      panel.scrollIntoView({block:"nearest"});
    };
  }

  function options() {
    try {
      const saved = JSON.parse(localStorage.getItem("jexpCols") || "{}");
      return { final_round:saved.__round || "0.5", final_na:!!saved.__na };
    } catch { return {}; }
  }

  /* @edition journal */
  // Used only with the allow-listed presentation returned by the importer, or our own export form.
  function rememberExport(p) {
    const read=k=>JSON.parse(localStorage.getItem(k)||"{}");
    const cols={...read("jexpCols"),...(p.cols||{})};
    const mode=p.sem_mode==="filter" ? (p.f_semester?"one":"all"):p.sem_mode;
    for(const [key,val] of Object.entries({__sem:mode,__sum:p.summary,__round:p.final_round,
      __na:p.final_na,__year:p.year_mode,__parts:p.parts})) if(val!=null)cols[key]=val;
    const appearance=read("jexpPresentation");
    for(const k of ["competencies","round_average","attendance_result","hide_semester_year","att_labels","semesters","f_semester"])
      if(p[k]!=null)appearance[k]=p[k];
    if(p.sem_mode && !p.f_semester)delete appearance.f_semester;
    if(p.sem_mode && !p.semesters?.length)delete appearance.semesters;
    localStorage.setItem("jexpCols",JSON.stringify(cols));
    localStorage.setItem("jexpMarks",JSON.stringify({...read("jexpMarks"),...(p.marks||{})}));
    localStorage.setItem("jexpPresentation",JSON.stringify(appearance));
  }

  // One group at a time: an identical name or topic in another group must
  // never contribute to this baseline. Compare only observed journal marks.
  function studentProfile(host, group, topics, state) {
    if (!host) return;
    if (!group || !group.students.length) {
      host.textContent = "Для персонального графика выберите одну группу со студентами.";
      return;
    }
    const students = group.students;
    if (!students.some(p => p.name === state.student)) state.student = "";
    if (!topics.some(t => t.code === state.topic)) state.topic = "";
    const topicLabel = t => [...new Set([journalCode(t), t.title, t.subject, t.semester].filter(Boolean))].join(" · ");
    host.innerHTML = `<div class="ji-profile-head"><div><h3>Студент и группа по темам</h3>
      <p class="small muted">Сопоставьте оценку с результатами остальных студентов той же группы.</p></div>
      <label>Студент<select class="input select" data-ji-student><option value="">Выберите студента</option>${students.map(s => `<option value="${esc(s.name)}">${esc(s.name)}</option>`).join("")}</select></label>
      <label>Тема<select class="input select" data-ji-topic><option value="">Все темы выборки</option>${topics.map(t => `<option value="${esc(t.code)}">${esc(topicLabel(t))}</option>`).join("")}</select></label></div>
      <div class="ji-profile-result" data-ji-profile-result></div>`;
    const student = host.querySelector("[data-ji-student]"), topic = host.querySelector("[data-ji-topic]");
    student.value = state.student;
    topic.value = state.topic;
    const value = (s,t) => {
      const c = s.cells?.[t.code];
      return c && !c.returned && !c.stale_grade && !c.missing_two
        && Number.isFinite(c.grade) && c.grade >= 2 && c.grade <= 5 ? c.grade : null;
    };
    const number = n => Number(n.toFixed(2)).toLocaleString("ru-RU");
    const redraw = () => {
      const area = host.querySelector("[data-ji-profile-result]");
      const person = students.find(s => s.name === student.value);
      state.student = student.value;
      state.topic = topic.value;
      if (!person) { area.replaceChildren(); return; }
      const others = students.filter(s => s !== person), selected = topics.filter(t => !topic.value || t.code === topic.value);
      let count = 0;
      const mark = n => n == null ? "—" : number(n);
      const chart = (n,css) => n == null ? "" : `<span aria-hidden="true" class="ji-profile-track"><i class="${css}" style="width:${(n/5)*100}%"></i></span>`;
      const rows = selected.map(t => {
        const mine = value(person,t);
        if (mine != null) count++;
        const vals = others.map(s => value(s,t)).filter(x => x != null);
        const avg = vals.length ? vals.reduce((sum,n) => sum+n,0)/vals.length : null;
        return `<tr><th scope="row">${esc(topicLabel(t))}</th>
          <td>${mark(mine)}${chart(mine,"mine")}</td><td>${mark(avg)}${chart(avg,"peers")}</td>
          <td>${vals.length} из ${others.length}</td></tr>`;
      }).join("");
      area.innerHTML = `<p><b>${esc(person.name)}</b> · оценено тем: ${count} из ${selected.length}.</p>
        <div class="ji-scroll" tabindex="0" role="region" aria-label="Оценки по темам"><table class="tp-table"><thead><tr>
        <th>Тема</th><th>Студент</th><th>Среднее остальных</th><th>У остальных есть оценка</th></tr></thead><tbody>${rows}</tbody></table></div>
        <p class="small muted">Шкала столбцов от 0 до 5. Прочерк означает, что нет оценки для сравнения. Берутся показанные в журнале оценки от 2 до 5; возвраты, прежние попытки и подставленные двойки за пропуск не учитываются. Это срез ячеек, не формула аттестации. Персональный выбор не меняет групповые графики и выгрузки.</p>`;
    };
    student.onchange = topic.onchange = redraw;
    redraw();
  }

  async function refreshGrade(options) {
    try { rememberExport(options); } catch { /* нет хранилища */ }
    if (S.view !== "journal") return;
    try {
      await loadJournal("journal", {final_round:options.final_round,final_na:options.final_na});
      if (S.view === "journal") renderJournal();
    } catch (e) { toast(String(e),"err"); }
  }

  function gradeButton(s) {
    const grade = s.semester_result?.grade || "—";
    return `<button type="button" class="ji-detail" data-jr-final="${esc(s.name)}"
      title="Как получился итог: ${esc(s.name)}">${esc(grade)}</button>`;
  }

  function calculation(group, student, filter) {
    if (!student?.semester_result) return;
    const r = student.semester_result;
    const included = new Set(r.included);
    const why = t => {
      const x = student.cells[t.code] || {};
      if (t.kind === "custom") return "Свой столбец, в средний не входит";
      if (t.kind === "exam") return "Аттестация учитывается отдельно";
      if (x.returned) return x.returned_debt ? "Возвращена на доработку, долг без оценки" : "Возвращена на доработку, без оценки";
      if (x.viol_debt || x.rule_debt) return included.has(t.code) ? "Есть долг, оценка учитывается" : "Долг вместо оценки";
      if (x.violation && x.grade != null && !included.has(t.code)) return "Оценка исключена из среднего по настройкам журнала. Нарушение не добавляет долг";
      if (x.missing_two) return "Автоматическая двойка за несданную работу";
      if (x.grade == null) return t.due ? "Нет оценки, есть долг" : "Нет оценки";
      if (x.raw != null && x.raw !== x.grade) return `Тест: ${fmtNum(x.raw)} заменено на ${fmtNum(x.grade)}`;
      return t.kind === "test" ? "Тест" : "Практическая работа";
    };
    const exact = n => Number(n.toPrecision(14)).toString().replace(".", ",");
    const scope = [group.name, filter.subject || "все предметы", filter.semester || "все семестры"].join(" · ");
    const formula = r.count ? `${exact(r.sum)} ÷ ${r.count} ≈ ${fmtNum(student.avg)}` : "Нет оценок для среднего";
    const rule = r.threshold > 0
      ? `Дробная часть от ${fmtNum(r.threshold)} включительно округляется вверх, меньшая — вниз. Оценка от 2 до 5.${student.avg === 0 ? " При нулевом среднем оценка не выставляется." : ""}`
      : "В параметрах выгрузки отключена итоговая оценка.";
    const debts = r.na_debt ? "При долге вместо оценки ставится «н/а»." : "Долги не заменяют итог на «н/а».";
    const list = orderedTopics(group).map(t => `<tr><td>${esc(t.code)}
        <small>${esc([t.title && t.title !== t.code ? t.title : "", t.semester, t.subject].filter(Boolean).join(" · "))}</small></td>
        <td>${student.cells[t.code]?.grade != null ? exact(student.cells[t.code].grade) : "—"}</td>
        <td>${included.has(t.code) ? `1/${r.count}` : "—"}</td><td>${why(t)}</td></tr>`).join("");
    const extra = (group.calcs || []).map(c => `<li><b>${esc(c.name)}: ${calcCell(student.calc?.[c.name],c)}</b>
      <code>${esc(c.expr)}</code> · ${c.error ? esc(c.error) : c.digits < 0 ? "округление до оценки" : `знаков после запятой: ${c.digits}`}</li>`).join("");
    simpleModal(`Итог · ${student.name}`, `<section class="ji-calc">
      <div class="muted small">${esc(scope)}</div>
      <h3>${formula} → ${esc(r.grade || "—")}</h3>
      <p>У всех учтённых оценок одинаковый вес. Среднее округляется до сотых. ${rule}</p>
      <p>Долгов: ${student.missing}. ${r.threshold ? debts : ""}</p>
      <div class="ji-scroll"><table class="tp-table"><thead><tr><th>Тема</th><th>Оценка</th><th>Вес</th><th>Учёт</th></tr></thead>
        <tbody>${list}</tbody></table></div>
      ${extra ? `<h3>Отдельные расчётные столбцы</h3><ul>${extra}</ul>` : ""}
      <p class="small muted">Итог считается из среднего по выбранным темам, без пользовательских формул. Порог и учёт долгов берутся из параметров выгрузки журнала.${!filter.semester ? " Для итога за один семестр выберите его в фильтре журнала." : ""}</p>
    </section>`, {width:820});
  }
  /* @end */

  /* @edition checking */
  // Стандартные PDF-шрифты не кодируют кириллицу; как в редакторе PDF,
  // рисуем системным шрифтом в повышенном разрешении без сетевых шрифтов.
  async function renderPdf(recipient) {
    if (!window.PDFLib) await new Promise((ok, fail) => {
      const script = document.createElement("script");
      script.src = "./vendor/pdf-lib.min.js";
      script.onload = ok;
      script.onerror = () => fail(Error("Не загрузилась локальная библиотека PDF."));
      document.head.appendChild(script);
    });
    const doc = await PDFLib.PDFDocument.create();
    const canvas = document.createElement("canvas");
    const width = 595, height = 842, margin = 44, right = width - margin;
    canvas.width = width * 2;
    canvas.height = height * 2;
    const ctx = canvas.getContext("2d", {alpha:false});
    ctx.scale(2, 2);
    const ink = "#162849", accent = "#17615f";
    const draw = (text,x,y,size,color,weight) => {
      ctx.fillStyle = color;
      ctx.font = `${weight} ${size}px "Segoe UI", Arial, sans-serif`;
      ctx.fillText(text,x,y);
    };
    let y = 0, page = 0;
    function begin() {
      if (++page > 100) throw Error("Больше 100 страниц в одном отзыве. Уменьшите выборку.");
      ctx.fillStyle = "white";
      ctx.fillRect(0,0,width,height);
      draw("ОТЗЫВ ПО РАБОТАМ", margin, 47, 11, accent, 700);
      draw(`Стр. ${page}`, width - 90, 47, 10, ink, 400);
      ctx.fillStyle = accent;
      ctx.fillRect(margin, 58, width - 2*margin, 1);
      y = 84;
    }
    async function finish() {
      const image = await doc.embedPng(canvas.toDataURL("image/png"));
      doc.addPage([width,height]).drawImage(image, {x:0, y:0, width,height});
    }
    async function space(want) {
      if (y + want <= height - margin) return;
      await finish();
      begin();
    }
    async function paragraph(value, size=11, color=ink, weight=400) {
      const lines = [];
      let line = "";
      ctx.font = `${weight} ${size}px "Segoe UI", Arial, sans-serif`;
      const fits = s => ctx.measureText(s).width <= right - margin;
      for (const word of value.split(/\s+/).filter(Boolean)) {
        const next = line ? line + " " + word : word;
        if (fits(next)) { line = next; continue; }
        if (line) lines.push(line);
        line = "";
        for (const c of word) {
          if (line && !fits(line+c)) { lines.push(line); line = ""; }
          line += c;
        }
      }
      if (line) lines.push(line);
      for (const text of lines) {
        await space(size * 0.4);
        draw(text, margin, y, size, color, weight);
        y += size * 1.48;
      }
    }
    begin();
    await paragraph(recipient.name,19,ink,700);
    if (recipient.group) await paragraph("Группа: " + recipient.group,11);
    for (const [i,work] of recipient.works.entries()) {
      y += 14;
      await space(70);
      await paragraph(`${i+1}. ${work.title}${work.semester ? " · "+work.semester : ""}`,14,ink,700);
      await paragraph(`Оценка: ${work.grade}`,13,accent,700);
      y += 4;
      for (const fix of work.fixes) {
        await paragraph("•  "+fix);
        y += 5;
      }
    }
    await finish();
    return doc.saveAsBase64();
  }

  async function feedback(rows) {
    if (window.BlindReview?.active()) return toast("Сначала верните ФИО в ведомости.", "err");
    const selected = rows.filter(r => S.sel.has(r.id));
    const scoped = S.sel.size ? selected : rows;
    const ids = scoped.filter(r => r.grade != null).map(r => r.id);
    if (!ids.length) return toast("Среди видимых и выбранных работ нет оценённых. Уточните фильтр или снимите выделение.", "err");
    const trigger = $("#fbPdf");
    if (!trigger || trigger.disabled) return;
    trigger.disabled = true;
    let recipients;
    try { ({recipients} = await api("feedback_packet", {ids})); }
    catch(e) { toast(String(e), "err"); return; }
    finally { trigger.disabled = false; }
    if (!trigger.isConnected || window.BlindReview?.active() || S.view !== "report") return;
    if (selected.length !== rows.filter(r => S.sel.has(r.id)).length || selected.some(r => !S.sel.has(r.id))) {
      return toast("Выбор работ изменился. Откройте отзывы ещё раз.", "err");
    }
    const workPreview = (w,i) => `<div class="ji-review"><small>Исходная работа: ${esc(w.source)}</small><b>${i+1}. ${esc(w.title)} · Оценка: ${esc(w.grade)}</b>
      ${w.semester ? `<small>${esc(w.semester)}</small>` : ""}
      <ul>${w.fixes.map(f=>`<li>${esc(f)}</li>`).join("")}</ul></div>`;
    const md = simpleModal("Персональные отзывы · PDF", `
      <div class="ji-info">${selected.length ? "Отмеченные" : "Все видимые"} оценённые работы: ${ids.length}.
        Один файл на студента в группе. Только сохранение в папку, без рассылки.
        <p class="muted small">Раскройте строки и сверьте получателей, оценки и текст. Имена из файлов без подтверждения нужно отметить вручную. Для другой выборки вернитесь к фильтрам ведомости.</p></div>
      <div class="ji-packets">${recipients.map((r,i)=>`<div class="ji-packet">
        <input type="checkbox" class="cbx" data-recipient="${i}" ${r.known ? "checked" : ""} aria-label="Сохранить для ${esc(r.name)}">
        <details><summary><b>${esc(r.name)}</b> · ${esc(r.group || "Без группы")} · работ: ${r.works.length}
          · ${r.works.length === 1 ? "оценка" : "оценки"}: ${r.works.map(w => esc(w.grade)).join("; ")}
          ${!r.known ? `<span class="chip warn">Сверьте автора</span>` : ""}
          <small>${esc(r.file)}</small></summary>${r.works.map(workPreview).join("")}</details></div>`).join("")}</div>`, {
      width:780, foot:`<label class="idea ji-verify"><input type="checkbox" class="cbx" id="jiVerified">Получатели, оценки, имена файлов и отзывы проверены</label>
        <div id="jiStatus" role="status" class="small"></div><button class="btn primary" id="jiSave" disabled>Сохранить PDF…</button>`});
    const root = md.el, boxes = $$("[data-recipient]", root);
    const verify = $("#jiVerified",root), save = $("#jiSave",root), status = $("#jiStatus",root);
    const chosen = () => boxes.filter(box=>box.checked && !box.dataset.saved);
    const refresh = () => {
      const n = chosen().length;
      verify.disabled = !n;
      save.disabled = !verify.checked || !n;
      save.textContent = `Сохранить PDF (${n})…`;
    };
    boxes.forEach(b => b.onchange = () => { verify.checked = false; refresh(); });
    verify.onchange = refresh;
    refresh();
    save.onclick = async () => {
      const list = chosen();
      if (!verify.checked || !list.length) return;
      const closed = () => !root.classList.contains("on") || !!window.BlindReview?.active();
      for (const el of [...boxes, verify, save]) el.disabled = true;
      let saved = 0, dir = "";
      try {
        [dir] = await pickFiles({directory:true, multiple:false, title:"Локальная папка для персональных PDF"});
        if (!dir || closed()) return;
        for (const b of list) {
          if (closed()) break;
          const person = recipients[+b.dataset.recipient];
          status.textContent = `${saved+1} из ${list.length}: ${person.name}`;
          const pdf = await renderPdf(person);
          if (closed()) break;
          await api("feedback_pdf", {ids, token:person.token, verified:true, dir, pdf});
          b.dataset.saved = "1";
          b.checked = false;
          b.closest(".ji-packet").querySelector("summary").append(" ✓ Сохранено");
          saved++;
        }
        const msg = `Сохранено PDF: ${saved} из ${list.length} · ${dir}`;
        status.textContent = msg;
        if (saved && !closed()) showSavedResult("Персональные отзывы PDF", dir, msg, {folder:true, warning:saved !== list.length});
      } catch(e) {
        status.textContent = `Сохранено: ${saved} из ${list.length}. ${e.message || e}`;
        if (saved && !closed()) showSavedResult("Персональные отзывы PDF", dir, status.textContent, {folder:true, warning:true});
        else toast(status.textContent,"err");
      } finally {
        boxes.forEach(b=>b.disabled=!!b.dataset.saved);
        verify.checked=false;
        refresh();
      }
    };
  }
  /* @end */
  return {matrix, options,
    /* @edition journal */
    rememberExport, refreshGrade, gradeButton, calculation, studentProfile,
    /* @end */
    /* @edition checking */
    feedback,
    /* @end */
  };
})();
