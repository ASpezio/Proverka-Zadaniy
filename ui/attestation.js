// Семестровая аттестация: UI редактирует правила, считает только ядро журнала.
"use strict";
const Attestation = (() => {
  const kinds = {credit:"Зачёт", graded_credit:"Зачёт с оценкой", exam:"Экзамен"};
  const scopeName = subject => subject || "Без предмета";
  const mark = value => value === "+" || value === "-" ? value : fmtNum(value);
  function periodLabel(name, hideYear) {
    const m = name.trim().match(/^([12](?:-й)? семестр)\s+(\d{4})\/(\d{2}|\d{4})$/iu);
    if (!m) return name;
    const end = Number(m[2]) + 1;
    if (Number(m[3]) !== end && Number(m[3]) !== end % 100) return name;
    return hideYear ? m[1] : m[1] + " " + m[2] + "/" + end;
  }

  // Группируем только соседние столбцы с одним и тем же исходным семестром.
  // Вариант, группа встроенных итогов и скрытые столбцы влияют на ширину строки.
  function periodHeaders(thead, cols, hideYear) {
    if (!thead || !cols.some(c => c.period)) return;
    const lead = thead.querySelector(".jvar") ? 3 : 2;
    const tail = thead.rows[0].cells.length - lead - cols.length;
    const groups = [];
    for (const {period = ""} of cols) {
      const prev = groups[groups.length - 1];
      if (prev?.period === period) prev.span++;
      else groups.push({period, span:1});
    }
    const pad = span => span > 0 ? `<th aria-hidden="true" colspan="${span}"></th>` : "";
    const bands = groups.map(({period, span}) => period
      ? `<th scope="colgroup" data-period="${esc(period)}" colspan="${span}" title="${esc(periodLabel(period, false))}"><span>${esc(periodLabel(period, hideYear))}</span></th>`
      : pad(span)).join("");
    thead.classList.add("with-semesters");
    thead.insertAdjacentHTML("afterbegin", `<tr class="jt-semesters">${pad(2)}${pad(lead - 2)}${bands}${pad(tail)}</tr>`);
    // Фамилии бывают длиннее минимальной ширины закреплённых столбцов.
    thead.style.setProperty("--jt-pin", thead.rows[0].cells[0].offsetWidth + 10 + "px");
  }

  // Границы берём из тех же периодов, что и при расчёте. Даты и названия
  // вроде «Осень» не обязаны сортироваться в порядке прохождения предмета.
  function columns(group, filter, topics, periods = []) {
    const order = new Map(), cols = topics.map(topic => ({topic, period:topic.semester}));
    (group.students[0]?.attestations || []).forEach((course, index) => {
      const terms = course.semesters.filter(t => !filter.semester || t.semester === filter.semester);
      for (const term of terms) {
        const period = term.semester, rank = course.academic_year + ":" + term.number;
        if (!order.has(period) || order.get(period) < rank) order.set(period, rank);
        if (term.show_column !== false) cols.push({course, index, period, title:term.number + " сем."});
      }
      if (terms.length && course.semesters.length > 1) cols.push({course, index, title:"Предмет"});
    });
    if (!order.size) periods.forEach((s,i) => order.set(s, String(i).padStart(6,"0")));
    if (order.size > 1) cols.sort((a,b) => {
      const left = order.get(a.period) || "~", right = order.get(b.period) || "~";
      return left < right ? -1 : left > right ? 1 : 0;
    });
    return {
      periods: (thead,hideYear) => periodHeaders(thead, cols, hideYear),
      head: render => cols.map(({topic,course,title}) => topic ? render(topic) :
        `<th class="sum at-head" title="${esc(scopeName(course.subject))} · ${kinds[course.kind]} · ${esc(course.academic_year)}"><small>${esc(scopeName(course.subject))}</small>${title}</th>`).join(""),
      cells: (student, render) => cols.map(({topic,index,period}) => {
        if (topic) return render(student, topic);
        const course = student.attestations[index];
        const item = period ? course.semesters.find(t => t.semester === period) : course;
        return `<td class="avg"><button type="button" class="ji-detail at-mark" data-at-sub="${esc(course.subject)}" data-at-name="${esc(student.name)}" data-at-semester="${esc(period || "")}"
          title="${esc(item.reason || (course.passed ? "Аттестация пройдена" : "Нужны результаты всех семестров"))}">${item.status==="test_rejected" ? "Не зачтён" : item.test_debt && item.status==="test" ? "Долг за тест" : mark(item.result)}${item.manual_credit || item.manual_minus || item.manual_grade!=null ? "<small>вручную</small>" : item.automatic ? "<small>автомат</small>" : ""}</button></td>`;
      }).join("")
    };
  }
  const opts = (entries,value) => entries.map(([id,text]) =>
    `<option value="${esc(String(id))}" ${String(id)===String(value)?"selected":""}>${esc(String(text))}</option>`).join("");
  const select = (id,title,choices,value) =>
    `<label class="field"><span>${title}</span><select class="select input" id="${id}">${opts(Object.entries(choices),value)}</select></label>`;
  const number = (id,title,value,max=5,step="0.01") =>
    `<label class="field"><span>${title}</span><input id="${id}" class="input" type="number" required min="0" max="${max}" step="${step}" value="${esc(String(value))}"></label>`;
  const check = (id,title,value) =>
    `<label class="idea"><input class="cbx" id="${id}" type="checkbox" ${value?"checked":""}><span>${title}</span></label>`;
  const unique = values => [...new Set(values.filter(Boolean))];
  const builtInSources = [
    ["avg", "Средний"], ["works", "Средний по работам"], ["tests", "Средний по тестам"],
    ["balanced", "Средний по работам и тестам"]
  ];
  const scoreNumber = value => value == null ? "нет значения" :
    Number(value).toLocaleString("ru-RU", {minimumFractionDigits:2, maximumFractionDigits:20, useGrouping:false});
  function sourceField(group, subject, terms, i, cumulative) {
    const term = terms[i], included = cumulative ? terms.slice(0,i+1) : [term];
    const current = term.auto_source || "avg";
    const groups = [
      ["Стандартные показатели", builtInSources],
      ["Работы, тесты и свои числовые столбцы", (group?.topics || []).filter(t => t.subject === subject &&
        ["work","test","custom"].includes(t.kind) && !t.attestation_final &&
        included.some(p => p.semester === t.semester && p.test_code !== t.code))
        .map(t => ["topic:" + t.code, [t.code_label || t.code, t.title, included.length > 1 ? t.semester : ""].filter(Boolean).join(" · ")])],
      ["Свои средние группы", (group?.averages || []).map(c => ["own:" + c.name, c.name])],
      ["Расчётные столбцы группы", (group?.calcs || []).map(c => ["calc:" + c.name, c.name])]
    ];
    // Правила предмета общие. Открытие в другой группе или удаление столбца
    // не должно незаметно заменить сохранённый источник первым пунктом списка.
    if (!groups.some(([,choices]) => choices.some(([key]) => key === current))) {
      groups.push(["Сохранённый источник", [[current, current.replace(/^(calc|own|topic):/, "") + " (недоступен для этого периода или группы)"]]]);
    }
    return `<label class="field"><span>Столбец для автомата · ${esc(term.semester)}</span>
      <select class="select input" id="atSource${i}" ${term.auto === false ? "disabled" : ""}>${groups.filter(([,choices])=>choices.length)
        .map(([label,choices])=>`<optgroup label="${esc(label)}">${opts(choices,current)}</optgroup>`).join("")}</select></label>`;
  }

  function yearOf(semester) {
    const now = new Date();
    const yyyy = Number(semester?.match(/(\d{4})\//)?.[1]) || (now.getFullYear() - (now.getMonth() < 8 ? 1 : 0));
    return `${yyyy}/${yyyy+1}`;
  }
  function defaultRule(subject, group, journal) {
    const found = unique((group?.topics || []).filter(t => t.subject === subject).map(t => t.semester));
    const existing = (journal.semesters || []).filter(s => found.includes(s));
    const initial = existing.includes(S.jFilter.subject && S.jFilter.subject!==subject ? "" : S.jFilter.semester)
      ? S.jFilter.semester : existing[0];
    const year = yearOf(initial);
    const name = initial || `1 семестр ${year.slice(0,5)}${year.slice(-2)}`;
    return {kind:"credit", attendance_mode:"subject", academic_year:year, semesters:[{semester:name,test_code:"",auto:true}]};
  }
  function form(r) {
    return `<form id="atForm" class="at-form">
      <div class="at-grid">
        ${select("atKind","Вид аттестации",kinds,r.kind)}
        <label class="field"><span>Учебный год</span><input id="atYear" class="input" required maxlength="9" value="${esc(r.academic_year)}" placeholder="2026/2027"></label>
        ${select("atCount","Длительность",{1:"Один семестр",2:"Два семестра"},r.semesters.length)}
        ${select("atMode","Средний, посещаемость и долги",{separate:"По семестрам",cumulative:"Накопительно"},r.cumulative?"cumulative":"separate")}
      </div>
      <section><h3>Семестры и итоговые тесты</h3>
        <p class="small muted">Выберите точные названия семестров из журнала. По умолчанию берётся единственный столбец «Итоговая аттестация» в этой группе и семестре. Можно указать обычный тест вместо него.</p>
        <div id="atTerms"></div>
        <p class="small muted">Столбец итога в журнале и выгрузке можно скрыть без изменения расчёта. В режиме «Авто» первый виден всегда, второй появляется с началом семестра по календарю или с первыми данными.</p>
        <div class="at-grid at-tests">
          ${select("atRequirement","Итоговый тест",{always:"Обязателен для всех",except_auto:"Кроме получивших автомат",optional:"Необязателен"},r.test_requirement || "always")}
          ${check("atAutoFive","Показывать жёлтую «5» за итоговый тест при автомате, если оценки ещё нет",r.auto_final_five)}
          ${number("atTestMin","Минимум за тест",r.test_min ?? 2.5)}
          ${select("atCheating","Списывание на тесте",{all:"Пересдать и закрыть все долги",retake:"Только пересдать",no_retake:"Не засчитывать тест, без пересдачи",ignore:"Не применять отдельное правило"},r.cheating || "all")}
        </div>
        <p class="small muted" id="atCheatingHelp"></p>
      </section>
      <section><h3>Автомат</h3>
        <div class="at-grid" id="atSources"></div>
        <p class="small muted">По умолчанию выбран прежний «Средний»: каждая оценка имеет одинаковый вес. Расчёт ведётся для выбранного предмета и семестра, а в режиме «Накопительно» включает и предыдущий семестр. В «Среднем по работам и тестам» работы и тесты имеют одинаковый вес. Свои средние и расчётные столбцы берутся из текущей группы по названию. Если выбранного столбца или оценки нет, автомат по другому показателю не выставляется.</p>
        <div class="at-grid">
          ${number("atAvg","Порог автомата, от",r.auto_average ?? 4.3)}
          ${number("atPct","Посещаемость от, %",r.auto_attendance ?? 100,100)}
          ${number("atAllowed","Долгов не больше",r.auto_debts ?? 0,10000,1)}
          ${select("atAttendance","Занятия",{subject:"Только по предмету",group:"Все занятия группы"},r.attendance_mode || "subject")}
        </div>
        <p class="small muted">Средний не включает итоговый тест. Укажите предмет в карточке занятия или привяжите его через выдачу тем. Если у группы один предмет, он определяется автоматически. При пороге выше нуля заполните все проведённые занятия. Пустая отметка снижает процент и не даёт получить автомат, даже если занятие не отмечено у всей группы.</p>
      </section>
      <section><h3>Задолженность</h3>
        <div class="at-grid">
          ${number("atLimit","Должник от, шт. (0: без порога)",r.debt_limit ?? 5,10000,1)}
          ${number("atAccepted","Работа принята от",r.accepted_min ?? 2.5)}
          ${check("atAll","После достижения порога сдать все обязательные работы",r.require_all!==false)}
          ${select("atViolationDebt","Нарушения по обычным работам и тестам",{journal:"Как в настройках журнала",count:"Считать долгом",ignore:"Не считать долгом"},r.ordinary_violation_debt || "journal")}
        </div>
        <p class="small muted">Сами пометки о нарушениях остаются. Долги за возвраты, несдачу, низкий балл и отдельные правила по комментариям сохраняются. Условия итогового теста и учёт оценок в среднем не меняются.</p>
        <p class="small muted">Должник фиксируется при попытке сдачи итогового теста, если достигнут порог. При включённом требовании сдать все работы преподаватель может зафиксировать одного студента на вкладке «Результаты», даже если сейчас долгов меньше порога. Долг только за итоговый тест не учитывается.</p>
      </section>
      <section id="atScoring"><h3>Как выставлять оценку</h3>
        <div class="at-grid">
          ${select("atScore","За семестр",{parts:"Среднее по категориям",all:"Среднее всех оценок",final:"Итоговый тест"},r.score_mode || "parts")}
          ${select("atCourse","За предмет",{average:"Среднее семестров",last:"Последний семестр"},r.course_mode || "average")}
          ${check("atRound","Округлять до оценки 2–5",r.round_grade)}
        </div>
        <p class="small muted">Категории: среднее за работы, среднее за обычные тесты и балл итогового теста. Учитываются только заполненные категории. При освобождении от итогового теста вместо его балла используется средний, если выбрана оценка только по тесту.</p>
      </section>
      <div id="atError" class="at-error" role="alert"></div>
    </form>`;
  }
  function results(group,subject,name,rule) {
    if (!rule) return "<p>Сначала сохраните правила аттестации.</p>";
    const columns = rule.semesters.map(t => `<th>${esc(t.semester)}</th>`).join("");
    if (!group) return "<p>Выберите группу в журнале.</p>";
    // Список группы не зависит от того, успели ли поставить первую оценку.
    const students = new Map((group.students || []).map(s=>[s.name,s]));
    const names = unique([...(group.roster || []), ...students.keys()]);
    const hasTopics = group.topics?.some(t=>t.subject===subject);
    const rows = names.filter(n=>!name || n===name).map(n=>{
      const s = students.get(n);
      const a = s?.attestations?.find(c=>c.subject===subject);
      if (!a || (subject && !hasTopics && !group.assigned_subjects?.includes(subject))) {
        return `<tr><th scope="row">${esc(n)}</th><td colspan="${rule.semesters.length+1}">Нет результатов по предмету</td></tr>`;
      }
      return `<tr><th scope="row">${esc(s.name)}</th>${a.semesters.map(t=>{
        const canFix = rule.require_all!==false && t.debts>0 && !t.locked;
        const canReset = (t.locked || t.cheated) && !t.confirmed && !t.at_limit;
        const values = [ `посещаемость ${t.attendance==null?"—":fmtNum(t.attendance)+" %"} (${t.visited}/${t.held})`, `долгов по работам: ${t.debts}`];
        const testScore = t.auto_test_grade === 5 ? '<span class="at-test-five">5 · автомат</span>' : t.test_raw != null && t.test_raw !== t.test_grade
          ? `исходный балл ${fmtNum(t.test_raw)}, оценка ${fmtNum(t.test_grade)}` : fmtNum(t.test_grade);
        if (t.auto_source !== "avg") values.unshift(`средний ${fmtNum(t.average)}`);
        if (t.attendance_unknown) values.push(`не отмечено: ${t.attendance_unknown}`);
        const autoDetail = t.manual_credit ? "" : t.auto_reason ? `Нет автомата: ${t.auto_reason}.`
          : t.eligible && !t.automatic && !t.test_exempt ? "Условия автомата выполнены, но итоговый тест обязателен." : "";
        return `<td><b>${mark(t.result)}${t.automatic?" · автомат":""}</b> ${esc(t.reason)}
          <div class="small at-source-result">Для автомата: ${esc(t.auto_source_label || "Средний")} · <b>${scoreNumber(t.auto_source_value)}</b> (порог ${scoreNumber(rule.auto_average ?? 4.3)})</div>
          ${t.auto_source_error && !String(autoDetail).includes(t.auto_source_error) ? `<div class="small">${esc(t.auto_source_error)}</div>` : ""}
          <div class="small muted">${values.join(" · ")}</div>
          ${autoDetail ? `<div class="small">${esc(autoDetail)}</div>` : ""}
          <div class="small">Тест: ${esc(t.test_code || "не выбран")} · ${testScore}${t.test_exempt?" (необязателен)":""}</div>
          ${t.test_debt && t.status !== "test" ? `<div class="small">Долг за итоговый тест. Нужен исходный балл от ${fmtNum(rule.test_min ?? 2.5)}</div>` : ""}
          ${t.debts ? `<div class="small">Долги: ${esc(t.debt_codes.join(", "))}</div>` : ""}
          ${t.strict && t.pending_codes.length ? `<div class="small">Осталось принять: ${esc(t.pending_codes.join(", "))}</div>` : ""}
          ${t.cheated && !t.manual_credit && !t.confirmed && !t.retake ? '<div class="small">Пересдача принята</div>' : ""}
          ${t.locked && (t.debts || t.pending_codes.length) ? '<div class="small">Должник зафиксирован</div>' : ""}
          ${rule.kind === "credit" ? `<button type="button" class="btn sm" data-at-credit="${esc(s.name)}" data-term="${esc(t.semester)}" data-enable="${!t.manual_credit}">${t.manual_credit ? "Снять ручной зачёт" : "Поставить + за семестр"}</button> <button type="button" class="btn sm ghost" data-at-minus="${esc(s.name)}" data-term="${esc(t.semester)}" data-mark="${t.manual_minus?"":"-"}">${t.manual_minus?"Снять ручной незачёт":"Поставить − за семестр"}</button>` : ""}
          ${!subject && rule.kind!=="credit" ? `<label class="field"><span>Итоговая оценка за семестр</span><select class="select input" data-at-grade="${esc(s.name)}" data-term="${esc(t.semester)}">${opts([["","По правилам"],...[2,3,4,5].map(n=>[n,String(n)])], t.manual_grade ?? "")}</select></label>` : ""}
          ${canFix ? `<button type="button" class="btn sm ghost" data-at-fix="${esc(s.name)}" data-term="${esc(t.semester)}" data-reset="false">Зафиксировать должника</button>` : ""}
          ${canReset ? `<button type="button" class="btn sm ghost" data-at-fix="${esc(s.name)}" data-term="${esc(t.semester)}" data-reset="true">Снять фиксацию</button>` : ""}
        </td>`;
      }).join("")}<td><b>${mark(a.result)}</b></td></tr>`;
    }).join("");
    return `<p>${esc(group?.name || "Группа не выбрана")} · ${kinds[rule.kind]} · ${esc(rule.academic_year)} · ${rule.cumulative?"Накопительно":"По семестрам"}</p>
      ${name?'<button type="button" class="btn sm ghost" id="atShowAll">Показать всю группу</button>':""}
      ${rows?`<div class="at-scroll"><table><thead><tr><th>Студент</th>${columns}<th>За предмет</th></tr></thead><tbody>${rows}</tbody></table></div>`:names.length?"<p>Студент не найден в выбранной группе.</p>":"<p>В группе пока нет студентов.</p>"}`;
  }

  async function open(preferred = null, name = "", focusSemester = "") {
    const requestedGroup = S.jGroup, host = $("#jBody");
    let journal;
    try { journal = await withPendingAction("journal-attestation", "Загружаю аттестацию…", () => api("journal")); }
    catch (e) { toast(String(e),"err"); return; }
    if (!journal || S.view !== "journal" || S.jGroup !== requestedGroup || $("#jBody") !== host) return;
    const activeGroup = () => journal.groups.find(g=>g.name===S.jGroup);
    const group = activeGroup();
    const all = unique([...(group?.assigned_subjects || []), ...(group?.topics || []).map(t=>t.subject),
      ...journal.subjects, ...Object.keys(journal.attestation_rules || {})]);
    if (!group && !all.length) {
      toast("Сначала укажите предмет в карточке темы или добавьте его в настройках.","err");
      return;
    }
    const present = unique([...(group?.assigned_subjects || []), ...(group?.topics || []).map(t=>t.subject)]);
    const localFirst = group && (group.unassigned_rule || group.topics?.some(t=>!t.subject) || !present.length);
    const selected = preferred==="" && group ? "" : [preferred,S.jFilter.subject].find(s=>all.includes(s)) ?? (localFirst ? "" : (present[0] || all[0] || ""));
    const choices = [...(group?[["",`Без предмета · ${group.name}`]]:[]),...all.map(s=>[s,s])];
    const md = simpleModal("Аттестация по предмету",`
      <div class="at-top"><label class="field"><span>Предмет или оценки группы без предмета</span>
      <select id="atSubject" class="input select">${opts(choices,selected)}</select></label>
      <div class="seg"><button id="atRules">Правила</button><button id="atResults">Результаты</button></div></div>
      <p class="small muted" id="atScope"></p><div id="atPane"></div>`, {width:1020,foot:`
      <button class="btn ghost danger" id="atDisable">Отключить для предмета</button><span style="flex:1"></span>
      <button class="btn ghost" id="atClose">Закрыть</button><button class="btn primary" id="atSave">Сохранить</button>`});
    md.el.classList.add("at-modal");
    const q = selector => $(selector,md.el);
    const value = id => q("#"+id).value;
    const yes = id => q("#"+id).checked;
    const num = id => Number(value(id));
    const subject = () => value("atSubject");
    const saved = () => !subject() ? activeGroup()?.unassigned_rule ?? null : Object.hasOwn(journal.attestation_rules || {},subject()) ? journal.attestation_rules[subject()] : null;
    const refresh = async () => withPendingAction(Symbol("journal-attestation-refresh"), "Пересчитываю аттестацию…", async () => {
      journal=await api("journal");
      await loadJournal();
      if (S.view==="journal") renderJournal();
    });
    q("#atClose").onclick=md.close;
    const message = error => {
      const field = q("#atError");
      if (field) {field.textContent=String(error);field.scrollIntoView({block:"nearest"});}
      else toast(String(error),"err");
    };

    let draft, dirty=false;
    const readTerms = () => Array.from(q("#atTerms").children, (_,i) =>
      ({semester:value("atSem"+i),test_code:value("atTest"+i),auto:yes("atAuto"+i),auto_source:value("atSource"+i),result_column:value("atColumn"+i)}));
    function paintTerms() {
      const count=num("atCount");
      const year=value("atYear");
      const defaults=[1,2].map(n=>`${n} семестр ${year.slice(0,5)}${year.slice(-2)}`);
      const semesters=unique([...journal.semesters,...defaults,...draft.map(t=>t.semester)]);
      const group=activeGroup();
      while(draft.length<count){
        const next=unique([...(group?.topics || []).filter(t=>t.subject===subject()).map(t=>t.semester),...defaults])
          .find(s=>!draft.some(t=>t.semester===s));
        draft.push({semester:next || defaults[1],test_code:"",auto:true});
      }
      q("#atMode").disabled=count===1;
      q("#atCourse").disabled=count===1;
      q("#atTerms").innerHTML=draft.slice(0,count).map((t,i)=>{
        const tests=(group?.topics || []).filter(x=>x.subject===subject() && x.semester===t.semester && ["test","exam"].includes(x.kind));
        const values=[["","Единственная итоговая аттестация"],...tests.map(x=>[x.code,[x.code_label||x.code,x.title].filter(Boolean).join(" · ")])];
        if (t.test_code && !tests.some(x=>x.code===t.test_code)) values.push([t.test_code,t.test_code+" (нет в группе)"]);
        return `<div class="at-period">
          <label class="field"><span>Период ${i+1}</span><select id="atSem${i}" class="input select">${opts(semesters.map(s=>[s,s]),t.semester)}</select></label>
          <label class="field"><span>Итоговый тест</span><select id="atTest${i}" class="input select">${opts(values,t.test_code)}</select></label>
          ${select("atColumn"+i,"Столбец итога",{auto:"Авто",show:"Показывать",hide:"Скрыть"},t.result_column || "auto")}
          ${check("atAuto"+i,"Автомат",t.auto!==false)}
          ${group?`<button type="button" class="btn sm" id="atMake${i}">+ Столбец теста</button>`:""}</div>`;
      }).join("");
      const paintSources=()=>{q("#atSources").innerHTML=draft.slice(0,count)
        .map((_,i)=>sourceField(group,subject(),draft,i,count===2 && value("atMode")==="cumulative")).join("");};
      paintSources();
      const capture=()=>readTerms().forEach((t,i)=>draft[i]=t);
      q("#atSources").onchange=capture;
      q("#atMode").onchange=()=>{capture();paintSources();};
      draft.slice(0,count).forEach((_,i)=>{
        q("#atSem"+i).onchange=()=>{capture();draft[i].test_code="";paintTerms();};
        q("#atTest"+i).onchange=()=>{capture();paintSources();};
        q("#atColumn"+i).onchange=capture;
        q("#atAuto"+i).onchange=()=>{capture();q("#atSource"+i).disabled=!draft[i].auto;};
        if(group)q("#atMake"+i).onclick=async()=>{
          capture();
          const semester=draft[i].semester;
          const base="Итог · "+scopeName(subject())+" · "+semester;
          let code=base,n=1;
          while(group.codes_all.includes(code))code=base+" · "+(++n);
          if(!await askConfirm(`Добавить пустой столбец «${code}» в группу «${group.name}»? Он останется в журнале, даже если не сохранять правила.`, {title:"Итоговый тест",ok:"Добавить"}))return;
          try {
            await api("journal_topic",{group:group.name,code,create_only:true,action:"set",topic:{kind:"exam",subject:subject(),semester,title:"Итоговый тест"}});
            await refresh();
            draft[i].test_code=code;dirty=true;paintTerms();
          } catch(e){message(e);}
        };
      });
    }
    const discard=async()=>!dirty || await askConfirm("Изменения правил не сохранены. Продолжить без сохранения?",{title:"Правила аттестации",ok:"Продолжить"});
    let current=selected, revision=0;
    async function paint(showResults) {
      const request=++revision;
      dirty=false;current=subject();
      const pane=q("#atPane");
      q("#atScope").textContent=subject() ? "Правила этого предмета действуют во всех группах." :
        `Только для группы «${activeGroup()?.name}»: учитываются оценки из столбцов, которым не назначен предмет. Оценки по названным предметам сюда не входят.`;
      q("#atDisable").textContent=subject()?"Отключить для предмета":"Отключить для этой группы";
      q("#atResults").classList.toggle("on",showResults);
      q("#atRules").classList.toggle("on",!showResults);
      q("#atSave").hidden=showResults;
      q("#atDisable").hidden=showResults || !saved();
      if(showResults) {
        // Без фильтра ядро не считает предметы, по которым у группы ещё нет тем.
        // Не подменяем общий снимок редактора выборкой одного предмета.
        const chosen=subject(), groupName=S.jGroup, rule=saved();
        let group=activeGroup();
        if(rule) {
          pane.innerHTML='<div class="thinking" role="status"><div class="spinner" aria-hidden="true"></div>Загружаю результаты…</div>';
          try {
            const scoped=await api("journal",{f_subject:chosen});
            if(request!==revision || !md.el.isConnected || chosen!==subject() || groupName!==S.jGroup)return;
            group=scoped.groups.find(g=>g.name===groupName);
          } catch(e) {
            if(request===revision && md.el.isConnected) pane.textContent=String(e);
            return;
          }
        }
        pane.innerHTML=results(group,chosen,name,rule);
        if(q("#atShowAll"))q("#atShowAll").onclick=()=>{name="";paint(true);};
        const creditButtons=$$("[data-at-credit]",pane);
        if(focusSemester) {
          creditButtons.find(b=>b.dataset.atCredit===name && b.dataset.term===focusSemester)?.focus();
          focusSemester="";
        }
        [...creditButtons,...$$("[data-at-minus]",pane)].forEach(b=>b.onclick=async()=>{
          if(request!==revision || !md.el.isConnected || chosen!==subject() || groupName!==S.jGroup)return;
          b.disabled=true;
          try {
            await api("journal_semester_credit",{group:groupName,student:b.dataset.atCredit??b.dataset.atMinus,subject:chosen,
              semester:b.dataset.term,academic_year:rule.academic_year,mark:b.dataset.mark??(b.dataset.enable==="true"?"+":"")});
            await refresh();
            if(md.el.isConnected && request===revision)await paint(true);
          }catch(e){b.disabled=false;message(e);}
        });
        $$("[data-at-grade]",pane).forEach(b=>b.onchange=async()=>{
          if(request!==revision || !md.el.isConnected || chosen!==subject() || groupName!==S.jGroup)return;
          b.disabled=true;
          try {
            await api("journal_group_grade",{group:groupName,student:b.dataset.atGrade,semester:b.dataset.term,academic_year:rule.academic_year,kind:rule.kind,grade:b.value===""?null:Number(b.value)});
            await refresh();
            if(md.el.isConnected && request===revision)await paint(true);
          }catch(e){if(md.el.isConnected && request===revision)await paint(true);message(e);}
        });
        $$("[data-at-fix]",pane).forEach(b=>b.onclick=async()=>{
          const reset=b.dataset.reset==="true";
          const student=b.dataset.atFix, semester=b.dataset.term;
          const resetText = saved()?.cheating === "no_retake"
            ? "Снять фиксацию по долгам? Текущие оценки и нарушения останутся."
            : "Убрать сохранённое обязательство по долгам и пересдаче? Текущие оценки и нарушения останутся.";
          if (!await askConfirm(`${student}, ${chosen}, ${semester}. ${reset?resetText:"До сдачи всех обязательных работ семестр не будет зачтён. Оценки и ранее выгруженные файлы не изменятся. Зафиксировать?"}`,
            {title:"Решение преподавателя",ok:reset?"Снять":"Зафиксировать"}))return;
          if(request!==revision || !md.el.isConnected || chosen!==subject() || groupName!==S.jGroup)return;
          try{
            await api("journal_attestation_fix",{group:groupName,student,semester,subject:chosen,academic_year:rule.academic_year,reset});
            await refresh();paint(true);
          }catch(e){message(e);}
        });
        return;
      }
      const r=saved() || defaultRule(subject(),activeGroup(),journal);
      pane.innerHTML=form(r);
      draft=r.semesters.map(t=>({...t}));
      paintTerms();
      const updateKind=()=>q("#atScoring").hidden=value("atKind")==="credit";
      updateKind();
      q("#atKind").onchange=updateKind;
      const updateCheating = () => {
        const mode = value("atCheating");
        q("#atCheatingHelp").textContent = mode === "no_retake"
          ? "Если вы вручную отметили списывание в ячейке итогового теста, семестр не засчитывается даже при проходном балле или автомате. Пересдача не назначается. Если пометка ошибочна, снимите её в ячейке."
          : mode === "ignore" ? "Применяются обычные условия предмета без отдельного правила за списывание."
          : "Списывание подтверждается вручную в ячейке теста. Для пересдачи введите новый балл и снимите пометку о нарушении. Текст отзыва сам по себе не считается подтверждением.";
      };
      q("#atCheating").onchange=updateCheating;
      updateCheating();
      q("#atCount").onchange=paintTerms;
      q("#atYear").onchange=()=>{if(/^\d{4}\/\d{4}$/.test(value("atYear")))paintTerms();};
      q("#atForm").oninput=()=>{dirty=true;};
      q("#atForm").onsubmit=e=>{e.preventDefault();q("#atSave").click();};
    }
    q("#atSubject").onchange=async()=>{
      if(!await discard()){q("#atSubject").value=current;return;}
      name="";paint(q("#atResults").classList.contains("on") && !!saved());
    };
    q("#atRules").onclick=()=>{if(!q("#atForm"))paint(false);};
    q("#atResults").onclick=async()=>{if(await discard())paint(true);};
    async function commit(remove){
      const rules={...journal.attestation_rules};
      const button=remove?q("#atDisable"):q("#atSave");
      if(remove) {
        if(!await askConfirm(subject()?"Отключить расчёт по этому предмету во всех группах? Оценки и отметки останутся в журнале.":"Отключить аттестацию без предмета только для этой группы? Оценки и ручные решения останутся в журнале.",{title:"Аттестация",ok:"Отключить"}))return;
        delete rules[subject()];
      }else{
        if(!q("#atForm").reportValidity())return;
        const semesters=readTerms();
        if(new Set(semesters.map(t=>t.semester)).size !== semesters.length){message("Выберите два разных семестра.");return;}
        Object.defineProperty(rules,subject(),{enumerable:true,configurable:true,value:{
          kind:value("atKind"), academic_year:value("atYear").trim(), semesters,
          cumulative:semesters.length===2 && value("atMode")==="cumulative",
          auto_average:num("atAvg"), auto_attendance:num("atPct"), auto_debts:num("atAllowed"), attendance_mode:value("atAttendance"),
          auto_final_five:yes("atAutoFive"), test_requirement:value("atRequirement"), test_min:num("atTestMin"), cheating:value("atCheating"),
          accepted_min:num("atAccepted"), debt_limit:num("atLimit"), require_all:yes("atAll"),
          ordinary_violation_debt:value("atViolationDebt"),
          score_mode:value("atScore"), round_grade:yes("atRound"), course_mode:value("atCourse")
        }});
      }
      button.disabled=true;
      try{
        if (!subject()) {
          if (!remove && !await askConfirm(`Сохранить правила для оценок без предмета только в группе «${activeGroup().name}»?`,{title:"Правила группы",ok:"Сохранить"}))return;
          await api("journal_group_rule",{group:activeGroup().name,previous:saved(),rule:remove ? null : rules[""]});
        } else if(!await saveSettings({attestation_rules:rules}))return;
        await refresh();paint(!remove);
      }catch(e){message(e);}
      finally{button.disabled=false;}
    }
    q("#atSave").onclick=()=>commit(false);
    q("#atDisable").onclick=()=>commit(true);
    paint(!!name);
  }
  return {columns,open};
})();
