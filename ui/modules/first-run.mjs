// Мастер только выбирает следующий экран. Он не меняет редакцию приложения,
// оценку, модель или маршрут отправки работ.
 /**
  * @typedef {{id:string,title:string,hint:string,start:string,lead:string,model?:()=>void}} StartRoute
  * @typedef {{el:HTMLElement,close:()=>void}} Dialog
  * @typedef {{routes:StartRoute[], preferred:string, dataDir:string, vault:boolean|null,
  *  modal:(title:string,body:string,options:{width:number,foot:string,canDismiss:()=>boolean})=>Dialog,
  *  esc:(s:string)=>string, refreshVault:()=>Promise<boolean>, enable:()=>Promise<void>,
  *  save:(id:string)=>Promise<boolean>, leave:(id:string)=>void}} Wizard
  */
/** @param {Wizard} ctx */
export function showFirstRun(ctx) {
  const {routes,esc}=ctx;
  let route=routes.find(item=>item.id===ctx.preferred) || routes[0];
  let step=1, busy=false, left=false, vault=ctx.vault;
  let protection="";
  const modal=ctx.modal("Первый запуск", '<div class="fr-welcome" id="frContent"></div>', {
    width:630, canDismiss:()=>!busy,
    foot:'<button type="button" class="btn ghost" id="frSkip">Позже</button><button type="button" class="btn" id="frBack" hidden>Назад</button><span class="fr-spacer"></span><button type="button" class="btn primary" id="frOk">Далее</button>'
  });
  const el=modal.el;
  /** @param {string} s */
  function one(s){return /** @type {HTMLElement} */ (el.querySelector(s));}
  const panel=one("#frContent");
  el.classList.add("fr-overlay");
  /** @param {string} id */
  function leave(id){if(!left){left=true;ctx.leave(id);}}
  const removed=new MutationObserver(()=>{if(!el.isConnected){removed.disconnect();leave("");}});
  removed.observe(document.body,{childList:true});
  /** @param {string} id */
  function exit(id){modal.close();leave(id);}
  function sync(){
    const submit=/** @type {HTMLButtonElement} */(one("#frOk"));
    submit.textContent=busy?"Сохраняю…":step===1?"Далее":route.start;
    submit.disabled=busy||(step===2&&(vault===null||(!vault&&!protection)));
    const back=/** @type {HTMLButtonElement} */(one("#frBack"));
    back.hidden=step===1;back.disabled=busy;
    /** @type {HTMLButtonElement} */(one("#frSkip")).disabled=busy;
    /** @type {HTMLButtonElement} */(one("[data-close]")).disabled=busy;
    panel.toggleAttribute("inert",busy);
  }
  /** @param {string} message */
  function status(message){one("#frError").textContent=message;}
  function draw(){
    const choices=routes.map(item=>'<label class="fr-choice"><input type="radio" name="frRoute" value="'+esc(item.id)+'" '+(item===route?'checked':'')+'><span><b>'+esc(item.title)+'</b><small>'+esc(item.hint)+'</small></span></label>').join("");
    let optional = "";
    /* @edition checking */
    if (route.model) optional = `<section class="fr-optional">
      <b>Нейросеть — по желанию</b>
      <p>Подключить Ollama или облачный сервис можно позже. Чтобы добавить задание, модель не нужна.</p>
      <button type="button" class="btn sm" id="frModelSetup">Подключить нейросеть…</button>
    </section>`;
    /* @end */
    panel.innerHTML='<div class="fr-kicker"><span>Шаг '+step+' из 2</span><i></i><span>'+ (step===1?'Начало работы':'Данные на этом компьютере')+'</span></div>'+
      (step===1?'<h3 tabindex="-1">'+(routes.length>1?'С чего начнём?':esc(route.title))+'</h3>'+
        (routes.length>1?'<fieldset class="fr-choices"><legend class="sr-only">Первый экран после настройки</legend>'+choices+'</fieldset>':'<p class="fr-lead">'+esc(route.hint)+'</p>')+
        '<details class="fr-other"><summary>Уже работали в программе? Другие настройки</summary><p>Если у вас есть копия, откройте её вместо настройки с нуля. Папку данных, оформление и обновления можно изменить отдельно.</p><div class="fr-actions"><button type="button" class="btn sm" id="frImp">Открыть копию…</button><button type="button" class="btn sm" id="frAdvanced">Все настройки</button></div></details>':
        '<h3 tabindex="-1">Как хранить данные?</h3><p class="fr-lead">'+esc(route.lead)+'</p>'+
        (vault===null?'<p role="status">Не удалось узнать, защищён ли профиль. Проверьте ещё раз, прежде чем продолжать.</p><button class="btn sm" id="frRetry">Проверить снова</button>':
        vault?'<p class="fr-protected"><b>Шифрование уже включено.</b> Защита профиля останется прежней.</p>':
        '<fieldset class="fr-choices"><legend class="sr-only">Защита данных</legend><label class="fr-choice"><input type="radio" name="frV" value="on"><span><b>Включить шифрование</b><small>После подтверждения сохраните код восстановления отдельно от компьютера.</small></span></label><label class="fr-choice"><input type="radio" name="frV" value="off"><span><b>Без шифрования</b><small>Тот, у кого есть доступ к папке, сможет прочитать данные.</small></span></label></fieldset>')+
        '<details class="fr-other"><summary>Где находится папка данных?</summary><p class="fr-path">'+esc(ctx.dataDir||'Текущая папка профиля')+'</p><p>Сменить её можно в настройках, в разделе «О программе».</p></details>'+
        optional)+
      '<p class="fr-error" role="status" id="frError"></p>';
    panel.querySelectorAll('input[name="frRoute"]').forEach(node=>{const radio=/** @type {HTMLInputElement} */(node);radio.onchange=()=>{route=routes.find(item=>item.id===radio.value)||route;};});
    panel.querySelectorAll('input[name="frV"]').forEach(node=>{const radio=/** @type {HTMLInputElement} */(node);radio.checked=radio.value===protection;radio.onchange=()=>{protection=radio.value;sync();};});
    if(one("#frAdvanced"))one("#frAdvanced").onclick=()=>exit("settings");
    if(one("#frImp"))one("#frImp").onclick=()=>exit("import");
    if(one("#frModelSetup"))one("#frModelSetup").onclick=()=>route.model?.();
    if(one("#frRetry"))one("#frRetry").onclick=async()=>{try{vault=await ctx.refreshVault();if(!left)draw();}catch(e){if(!left)status(String(e));}};
    sync();one("h3").focus({preventScroll:true});
  }
  one("#frSkip").onclick=()=>exit("");
  one("#frBack").onclick=()=>{step=1;draw();};
  one("#frOk").onclick=async()=>{
    if(busy)return;
    if(step===1){step=2;draw();return;}
    if(vault===null||(!vault&&!protection))return;
    busy=true;sync();status("");
    try{
      if(!vault&&protection==="on"){await ctx.enable();vault=true;}
      if(!await ctx.save(route.id))throw Error("Не удалось сохранить выбор. Попробуйте ещё раз.");
      busy=false;exit(route.id);
    }catch(e){
      try{vault=await ctx.refreshVault();}catch{vault=null;}
      busy=false;draw();status(String(e));
    }
  };
  draw();
}
