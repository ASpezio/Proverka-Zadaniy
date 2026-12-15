// Семестровая аттестация: UI редактирует правила, считает только ядро журнала.
"use strict";
const Attestation = (() => {
  const kinds = {credit:"Зачёт", graded_credit:"Зачёт с оценкой", exam:"Экзамен"};
  const mark = value => value === "+" ? "+" : fmtNum(value);
  const fields = (student, filter) => (student.attestations || []).flatMap(course => {
    const terms = course.semesters.filter(t => !filter.semester || t.semester === filter.semester);
    return terms.map(t => ({course, item:t, title:t.number + " сем."})).concat(
      terms.length && course.semesters.length > 1 ? [{course,item:course,title:"Предмет"}] : []);
  });
  const head = (group,filter) => fields(group.students[0], filter).map(({course,title}) =>
    `<th class="sum at-head" title="${esc(course.subject)} · ${kinds[course.kind]} · ${esc(course.academic_year)}"><small>${esc(course.subject)}</small>${title}</th>`).join("");
  const cells = (student,filter) => fields(student, filter).map(({course,item}) =>
    `<td class="avg"><button type="button" class="ji-detail at-mark" data-at-sub="${esc(course.subject)}" data-at-name="${esc(student.name)}"
      title="${esc(item.reason || (course.passed ? "Аттестация пройдена" : "Нужны результаты всех семестров"))}">${mark(item.result)}${item.automatic ? "<small>автомат</small>" : ""}</button></td>`).join("");
  const opts = (entries,value) => entries.map(([id,text]) =>
    `<option value="${esc(String(id))}" ${String(id)===String(value)?"selected":""}>${esc(String(text))}</option>`).join("");
  const select = (id,title,choices,value) =>
    `<label class="field"><span>${title}</span><select class="select input" id="${id}">${opts(Object.entries(choices),value)}</select></label>`;
  const number = (id,title,value,max=5,step="0.01") =>
    `<label class="field"><span>${title}</span><input id="${id}" class="input" type="number" required min="0" max="${max}" step="${step}" value="${esc(String(value))}"></label>`;
  const check = (id,title,value) =>
    `<label class="idea"><input class="cbx" id="${id}" type="checkbox" ${value?"checked":""}><span>${title}</span></label>`;
  const unique = values => [...new Set(values.filter(Boolean))];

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
    return {kind:"credit", academic_year:year, semesters:[{semester:name,test_code:"",auto:true}]};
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
        <div class="at-grid">
          ${select("atRequirement","Итоговый тест",{always:"Обязателен для всех",except_auto:"Кроме получивших автомат",optional:"Необязателен"},r.test_requirement || "always")}
          ${number("atTestMin","Минимум за тест",r.test_min ?? 2.5)}
          ${select("atCheating","Списывание на тесте",{all:"Пересдать и закрыть все долги",retake:"Только пересдать",ignore:"Не применять отдельное правило"},r.cheating || "all")}
        </div>
        <p class="small muted">Списывание подтверждается вручную в ячейке теста. Для пересдачи введите новый балл и снимите пометку о нарушении. Текст отзыва сам по себе не считается подтверждением.</p>
      </section>
      <section><h3>Автомат</h3>
        <div class="at-grid">
          ${number("atAvg","Средний от",r.auto_average ?? 4.3)}
          ${number("atPct","Посещаемость от, %",r.auto_attendance ?? 100,100)}
          ${number("atAllowed","Долгов не больше",r.auto_debts ?? 0,10000,1)}
          ${select("atAttendance","Занятия",{subject:"Только по предмету",group:"Все занятия группы"},r.attendance_mode || "subject")}
        </div>
        <p class="small muted">Средний не включает итоговый тест. Укажите предмет в карточке занятия или привяжите его через выдачу тем. Если у группы один предмет, он определяется автоматически. При пороге выше нуля без отметок автомат не выдаётся.</p>
      </section>
      <section><h3>Задолженность</h3>
        <div class="at-grid">
          ${number("atLimit","Должник от, шт. (0: без порога)",r.debt_limit ?? 5,10000,1)}
          ${number("atAccepted","Работа принята от",r.accepted_min ?? 2.5)}
          ${check("atAll","После достижения порога сдать все обязательные работы",r.require_all!==false)}
        </div>
        <p class="small muted">Должник фиксируется при попытке сдачи итогового теста или вручную на вкладке «Результаты». Обязательные работы с оценкой ниже порога, непринятые и несданные в срок считаются долгами.</p>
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
    if (!rule) return '<p>Сначала сохраните правила предмета.</p>';
    const columns = rule.semesters.map(t => `<th>${esc(t.semester)}</th>`).join("");
    const rows = (group?.students || []).filter(s=>!name || s.name===name).map(s=>{
      const a = s.attestations?.find(c=>c.subject===subject);
      if (!a) return "";
      return `<tr><th scope="row">${esc(s.name)}</th>${a.semesters.map(t=>{
        const canFix = rule.require_all!==false && t.at_limit && !t.locked;
        const canReset = (t.locked || t.cheated) && !t.confirmed && !t.at_limit;
        const values = [`средний ${fmtNum(t.average)}`, `посещаемость ${t.attendance==null?"—":fmtNum(t.attendance)+" %"} (${t.visited}/${t.held})`, `долгов: ${t.debts}`];
        if (t.attendance_unknown) values.push(`не отмечено: ${t.attendance_unknown}`);
        return `<td><b>${mark(t.result)}${t.automatic?" · автомат":""}</b> ${esc(t.reason)}
          <div class="small muted">${values.join(" · ")}</div>
          <div class="small">Тест: ${esc(t.test_code || "не выбран")} · ${fmtNum(t.test_grade)}${t.test_exempt?" (необязателен)":""}</div>
          ${t.debts ? `<div class="small">Долги: ${esc(t.debt_codes.join(", "))}</div>` : ""}
          ${t.strict && t.pending_codes.length ? `<div class="small">Осталось принять: ${esc(t.pending_codes.join(", "))}</div>` : ""}
          ${t.cheated && !t.retake ? '<div class="small">Пересдача принята</div>' : ""}
          ${canFix || canReset ? `<button type="button" class="btn sm ghost" data-at-fix="${esc(s.name)}" data-term="${esc(t.semester)}" data-reset="${canReset}">${canReset?"Снять фиксацию":"Зафиксировать должника"}</button>` : ""}
        </td>`;
      }).join("")}<td><b>${mark(a.result)}</b></td></tr>`;
    }).join("");
    return `<p>${esc(group?.name || "Группа не выбрана")} · ${kinds[rule.kind]} · ${esc(rule.academic_year)} · ${rule.cumulative?"Накопительно":"По семестрам"}</p>
      ${name?'<button type="button" class="btn sm ghost" id="atShowAll">Показать всю группу</button>':""}
      ${rows?`<div class="at-scroll"><table><thead><tr><th>Студент</th>${columns}<th>За предмет</th></tr></thead><tbody>${rows}</tbody></table></div>`:"<p>В группе пока нет студентов.</p>"}`;
  }

  async function open(preferred = "", name = "") {
    let journal;
    try { journal = await api("journal"); }
    catch (e) { toast(String(e),"err"); return; }
    if (S.view !== "journal") return;
    const activeGroup = () => journal.groups.find(g=>g.name===S.jGroup);
    const all = unique([...(activeGroup()?.topics || []).map(t=>t.subject), ...journal.subjects, ...Object.keys(journal.attestation_rules || {})]);
    if (!all.length) {
      toast("Сначала укажите предмет в карточке темы или добавьте его в настройках.","err");
      return;
    }
    const selected = [preferred,S.jFilter.subject].find(s=>all.includes(s)) || all[0];
    const md = simpleModal("Аттестация по предмету",`
      <div class="at-top"><label class="field"><span>Предмет · правила для всех групп</span>
      <select id="atSubject" class="input select">${opts(all.map(s=>[s,s]),selected)}</select></label>
      <div class="seg"><button id="atRules">Правила</button><button id="atResults">Результаты</button></div></div>
      <div id="atPane"></div>`, {width:1020,foot:`
      <button class="btn ghost danger" id="atDisable">Отключить для предмета</button><span style="flex:1"></span>
      <button class="btn ghost" id="atClose">Закрыть</button><button class="btn primary" id="atSave">Сохранить</button>`});
    md.el.classList.add("at-modal");
    const q = selector => $(selector,md.el);
    const value = id => q("#"+id).value;
    const yes = id => q("#"+id).checked;
    const num = id => Number(value(id));
    const subject = () => value("atSubject");
    const saved = () => Object.hasOwn(journal.attestation_rules || {},subject()) ? journal.attestation_rules[subject()] : null;
    const refresh = async () => {
      journal=await api("journal");
      await loadJournal();
      if (S.view==="journal") renderJournal();
    };
    q("#atClose").onclick=md.close;
    const message = error => {
      const field = q("#atError");
      if (field) {field.textContent=String(error);field.scrollIntoView({block:"nearest"});}
      else toast(String(error),"err");
    };

    let draft, dirty=false;
    const readTerms = () => Array.from(q("#atTerms").children, (_,i) =>
      ({semester:value("atSem"+i),test_code:value("atTest"+i),auto:yes("atAuto"+i)}));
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
        const values=[["","Единственная итоговая аттестация"],...tests.map(x=>[x.code,[x.code,x.title].filter(Boolean).join(" · ")])];
        if (t.test_code && !tests.some(x=>x.code===t.test_code)) values.push([t.test_code,t.test_code+" (нет в группе)"]);
        return `<div class="at-period">
          <label class="field"><span>Период ${i+1}</span><select id="atSem${i}" class="input select">${opts(semesters.map(s=>[s,s]),t.semester)}</select></label>
          <label class="field"><span>Итоговый тест</span><select id="atTest${i}" class="input select">${opts(values,t.test_code)}</select></label>
          ${check("atAuto"+i,"Автомат",t.auto!==false)}
          ${group?`<button type="button" class="btn sm" id="atMake${i}">+ Столбец теста</button>`:""}</div>`;
      }).join("");
      const capture=()=>readTerms().forEach((t,i)=>draft[i]=t);
      draft.slice(0,count).forEach((_,i)=>{
        q("#atSem"+i).onchange=()=>{capture();draft[i].test_code="";paintTerms();};
        q("#atTest"+i).onchange=q("#atAuto"+i).onchange=capture;
        if(group)q("#atMake"+i).onclick=async()=>{
          capture();
          const semester=draft[i].semester;
          const base="Итог · "+subject()+" · "+semester;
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
    let current=selected;
    function paint(showResults) {
      dirty=false;current=subject();
      const pane=q("#atPane");
      q("#atResults").classList.toggle("on",showResults);
      q("#atRules").classList.toggle("on",!showResults);
      q("#atSave").hidden=showResults;
      q("#atDisable").hidden=showResults || !saved();
      if(showResults) {
        pane.innerHTML=results(activeGroup(),subject(),name,saved());
        if(q("#atShowAll"))q("#atShowAll").onclick=()=>{name="";paint(true);};
        $$("[data-at-fix]",pane).forEach(b=>b.onclick=async()=>{
          const reset=b.dataset.reset==="true";
          const student=b.dataset.atFix, semester=b.dataset.term;
          if (!await askConfirm(`${student}, ${semester}. ${reset?"Убрать сохранённое обязательство по долгам и пересдаче? Текущие оценки и нарушения останутся.":"Зафиксировать обязанность закрыть все обязательные работы?"}`,
            {title:"Решение преподавателя",ok:reset?"Снять":"Зафиксировать"}))return;
          try{
            await api("journal_attestation_fix",{group:S.jGroup,student,semester,subject:subject(),reset});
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
      q("#atCount").onchange=paintTerms;
      q("#atYear").onchange=()=>{if(/^\d{4}\/\d{4}$/.test(value("atYear")))paintTerms();};
      q("#atForm").oninput=()=>{dirty=true;};
      q("#atForm").onsubmit=e=>{e.preventDefault();q("#atSave").click();};
    }
    q("#atSubject").onchange=async()=>{
      if(!await discard()){q("#atSubject").value=current;return;}
      name="";paint(false);
    };
    q("#atRules").onclick=()=>{if(!q("#atForm"))paint(false);};
    q("#atResults").onclick=async()=>{if(await discard())paint(true);};
    async function commit(remove){
      const rules={...journal.attestation_rules};
      const button=remove?q("#atDisable"):q("#atSave");
      if(remove) {
        if(!await askConfirm("Отключить расчёт по этому предмету во всех группах? Оценки и отметки останутся в журнале.",{title:"Аттестация",ok:"Отключить"}))return;
        delete rules[subject()];
      }else{
        if(!q("#atForm").reportValidity())return;
        const semesters=readTerms();
        if(new Set(semesters.map(t=>t.semester)).size !== semesters.length){message("Выберите два разных семестра.");return;}
        Object.defineProperty(rules,subject(),{enumerable:true,configurable:true,value:{
          kind:value("atKind"), academic_year:value("atYear").trim(), semesters,
          cumulative:semesters.length===2 && value("atMode")==="cumulative",
          auto_average:num("atAvg"), auto_attendance:num("atPct"), auto_debts:num("atAllowed"), attendance_mode:value("atAttendance"),
          test_requirement:value("atRequirement"), test_min:num("atTestMin"), cheating:value("atCheating"),
          accepted_min:num("atAccepted"), debt_limit:num("atLimit"), require_all:yes("atAll"),
          score_mode:value("atScore"), round_grade:yes("atRound"), course_mode:value("atCourse")
        }});
      }
      button.disabled=true;
      try{
        if(!await saveSettings({attestation_rules:rules}))return;
        await refresh();paint(!remove);
      }catch(e){message(e);}
      finally{button.disabled=false;}
    }
    q("#atSave").onclick=()=>commit(false);
    q("#atDisable").onclick=()=>commit(true);
    paint(!!name);
  }
  return {head,cells,open};
})();
