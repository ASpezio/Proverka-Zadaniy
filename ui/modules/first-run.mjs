// Выбор в мастере живёт только в памяти до последнего шага. Формат журнала
// меняет проверенный перенос ядра, а не флаг в общих настройках.
/**
 * @typedef {{id:string,title:string,hint:string,start:string,lead:string,model?:()=>void}} StartRoute
 * @typedef {{backend:string,protected:boolean,issue?:string,cleanup?:boolean}} StoreInfo
 * @typedef {{read:()=>Promise<StoreInfo>,change:(target:string)=>Promise<void>}} Store
 * @typedef {{el:HTMLElement,close:()=>void}} Dialog
 * @typedef {{routes:StartRoute[], preferred:string, edition:string, dataDir:string, vault:boolean|null,
 * storage?:Store, storeInfo:StoreInfo|null, styles:{id:string,name:string,palette:boolean}[],themes:{id:string,name:string}[],suggestTheme:(id:string)=>string,style:string,size:number,
 * preview:(node:HTMLElement,id:string,size:number,theme:string)=>void,
 * modal:(title:string,body:string,options:{width:number,foot:string,canDismiss:()=>boolean})=>Dialog,
 * esc:(s:string)=>string, refreshVault:()=>Promise<boolean>, enable:()=>Promise<void>,
 * save:(id:string,style:string,size:number,theme:string)=>Promise<boolean>, leave:(id:string)=>void}} Wizard
 */
/** @param {Wizard} ctx */
export function showFirstRun(ctx) {
  const {routes,esc,storage}=ctx;
  let route=routes.find(item=>item.id===ctx.preferred) || routes[0];
  const steps=["Начало работы","Защита профиля",...(storage?["Формат журнала"]:[]),"Рабочее место"];
  let step=0, busy=false, left=false, vault=ctx.vault, info=ctx.storeInfo;
  let protection="", target="keep", style=ctx.style, size=ctx.size, palette="", lastStep=-1;
  const paletteEnabled=()=>!!ctx.styles.find(x=>x.id===style)?.palette;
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
    submit.textContent=busy?"Сохраняю…":step===steps.length-1?route.start:"Далее";
    submit.disabled=busy||(step===1&&(vault===null||(!vault&&!protection)));
    const back=/** @type {HTMLButtonElement} */(one("#frBack"));
    back.hidden=step===0;back.disabled=busy;
    /** @type {HTMLButtonElement} */(one("#frSkip")).disabled=busy;
    /** @type {HTMLButtonElement} */(one("[data-close]")).disabled=busy;
    panel.toggleAttribute("inert",busy);
  }
  /** @param {string} message */
  function status(message){one("#frError").textContent=message;}
  /** @param {string} name @param {string} value @param {string} selected @param {string} label @param {string} hint @param {boolean} [disabled] @param {string} [minus] */
  function choice(name,value,selected,label,hint,disabled=false,minus=""){
    return '<label class="fr-choice"><input type="radio" name="'+esc(name)+'" value="'+esc(value)+'" '+(value===selected?'checked ':'')+(disabled?'disabled':'')+'><span><b>'+esc(label)+'</b><small>'+(minus?'<strong>Плюс:</strong> ':'')+esc(hint)+'</small>'+(minus?'<small><strong>Минус:</strong> '+esc(minus)+'</small>':'')+'</span></label>';
  }
  const known=()=>info?.backend==="json"||info?.backend==="sqlite";
  const active=()=>info?.backend==="sqlite"?"SQLite":info?.backend==="json"?"JSON":"формат требует проверки";
  const protectedNow=()=>!!vault || protection==="on" || !!info?.protected;
  const storageLocked=()=>!known() || !!info?.cleanup || protectedNow();
  function draw(){
    const choices=routes.map(item=>choice("frRoute",item.id,route.id,item.title,item.hint)).join("");
    let optional = "";
    /* @edition checking */
    if (route.model) optional = '<section class="fr-optional"><b>Нейросеть — по желанию</b><p>Задание можно добавить без модели. Отдельный мастер подключения сохраняет провайдера только по вашему подтверждению.</p><button type="button" class="btn sm" id="frModelSetup">Подключить нейросеть…</button></section>';
    /* @end */
    const encryptionBlocked=storage && (!known() || info?.backend==="sqlite" || info?.cleanup);
    let body;
    if(step===0)body='<h3 tabindex="-1">'+(routes.length>1?'С чего начнём?':esc(route.title))+'</h3><p class="fr-lead">'+esc(ctx.edition)+'. Выбор первого экрана не меняет состав приложения.</p>'+
      (routes.length>1?'<fieldset class="fr-choices"><legend class="sr-only">Первый экран после настройки</legend>'+choices+'</fieldset>':'<p>'+esc(route.hint)+'</p>')+
      '<details class="fr-other"><summary>Уже работали в программе? Другие настройки</summary><p>Откройте сохранённую копию вместо настройки с нуля или перейдите к параметрам существующего профиля.</p><div class="fr-actions"><button type="button" class="btn sm" id="frImp">Открыть копию…</button><button type="button" class="btn sm" id="frAdvanced">Все настройки</button></div></details>';
    else if(step===1)body='<h3 tabindex="-1">Защитить данные на компьютере?</h3>'+
      (vault===null?'<p role="status">Не удалось узнать, защищён ли профиль. Проверьте ещё раз, прежде чем продолжать.</p><button class="btn sm" id="frRetry">Проверить снова</button>':
      vault?'<p class="fr-protected"><b>Шифрование уже включено.</b> Защита профиля останется прежней.</p>':
      '<fieldset class="fr-choices"><legend class="sr-only">Защита данных</legend>'+
      choice("frV","on",protection,"Включить шифрование",encryptionBlocked?'Сначала проверьте хранилище журнала в настройках и верните его в JSON.':'После подтверждения сохраните код восстановления отдельно от компьютера.',!!encryptionBlocked)+
      choice("frV","off",protection,"Без шифрования","Тот, у кого есть доступ к папке, сможет прочитать данные.")+'</fieldset>')+
      '<details class="fr-other"><summary>Где находится папка данных?</summary><p class="fr-path">'+esc(ctx.dataDir||'Текущая папка профиля')+'</p><p>Сменить её можно в настройках, в разделе «О программе».</p></details>'+optional;
    else if(step===2 && storage)body='<h3 tabindex="-1">В каком формате вести журнал?</h3><p class="fr-lead">Формат относится к журналу, а не к работам и заданиям. Сейчас: <b>'+esc(active())+'</b>.</p>'+
      '<fieldset class="fr-choices"><legend class="sr-only">Формат хранения журнала</legend>'+
      choice("frStorage","keep",target,"Пропустить, не менять формат","В новом профиле останется JSON. Выбор доступен и в настройках.")+
      choice("frStorage","json",target,"JSON","Один текстовый файл, совместимый с шифрованием и прежними версиями.",!known()||!!info?.cleanup||(protectedNow()&&info?.backend!=="json"),"При изменении пересохраняется весь журнал.")+
      choice("frStorage","sqlite",target,"SQLite","Для больших журналов: при правке обновляются отдельные записи.",storageLocked(),"Несовместим с шифрованием профиля. Перед открытием в прежней версии верните журнал в JSON.")+'</fieldset>'+
      (protectedNow()?'<p class="fr-protected">SQLite недоступен при шифровании. Мастер не отключает защиту.</p>':'')+
      (!known()||info?.cleanup?'<p class="fr-protected">Состояние хранилища требует проверки. Можно продолжить без переноса.</p><button type="button" class="btn sm" id="frRetryStore">Проверить снова</button>':'');
    else body='<h3 tabindex="-1">Готово к работе</h3><p class="fr-lead">'+esc(route.lead)+'</p>'+
      '<div class="fr-look"><label class="field"><span>Стиль интерфейса</span><select class="select input" id="frStyle">'+ctx.styles.map(s=>'<option value="'+esc(s.id)+'" '+(style===s.id?'selected':'')+'>'+esc(s.name)+'</option>').join("")+'</select></label>'+
      '<label class="field"><span>Цветовая схема</span><select class="select input" id="frTheme" aria-describedby="frThemeHint">'+ctx.themes.map(t=>'<option value="'+esc(t.id)+'">'+esc(t.name)+'</option>').join("")+'</select><small id="frThemeHint" hidden>У этого стиля свои цвета.</small></label>'+
      '<label class="field fr-size"><span>Размер текста: <output id="frSizeVal"></output></span><input id="frSize" type="range" min="12.5" max="18" step="0.5" value="'+size+'"></label></div>'+
      '<div class="pv fr-sample" id="frPreview"><strong>Ваше рабочее место</strong><span>Так будут выглядеть заголовки и основной текст.</span></div>'+
      '<dl class="fr-summary"><dt>Первый экран</dt><dd>'+esc(route.title)+'</dd><dt>Защита</dt><dd>'+(vault?'Шифрование включено':protection==="on"?'Включить шифрование':'Без шифрования')+'</dd>'+
      (storage?'<dt>Журнал</dt><dd>'+(target==="keep"?'Без изменений: '+esc(active()):target===info?.backend?esc(active()):'Перенести в '+(target==="sqlite"?'SQLite с проверкой и копией JSON':'JSON с проверкой и удалением рабочей SQLite'))+'</dd>':'')+'<dt>Оформление</dt><dd id="frLookSummary"></dd></dl>';
    const enter=lastStep>=0&&lastStep!==step;
    lastStep=step;
    const meter='<div class="fr-meter" aria-hidden="true">'+steps.map((_,i)=>'<span class="'+(i===step?'current':i<step?'complete':'')+'"></span>').join("")+'</div>';
    panel.innerHTML='<div class="fr-kicker"><span>Шаг '+(step+1)+' из '+steps.length+'</span><i></i><span>'+esc(steps[step])+'</span></div>'+meter+'<div class="fr-stage'+(enter?' enter':'')+'">'+body+'</div><p class="fr-error" role="status" id="frError"></p>';
    panel.querySelectorAll('input[type="radio"]').forEach(node=>{
      const radio=/** @type {HTMLInputElement} */(node);
      radio.onchange=()=>{
        if(radio.name==="frRoute")route=routes.find(item=>item.id===radio.value)||route;
        if(radio.name==="frV"){protection=radio.value;if(protectedNow()&&target==="sqlite")target="keep";}
        if(radio.name==="frStorage")target=radio.value;
        sync();
      };
    });
    if(one("#frAdvanced"))one("#frAdvanced").onclick=()=>exit("settings");
    if(one("#frImp"))one("#frImp").onclick=()=>exit("import");
    if(one("#frModelSetup"))one("#frModelSetup").onclick=()=>route.model?.();
    if(one("#frRetry"))one("#frRetry").onclick=async()=>{try{vault=await ctx.refreshVault();if(!left)draw();}catch(e){if(!left)status(String(e));}};
    if(one("#frRetryStore") && storage)one("#frRetryStore").onclick=async()=>{try{info=await storage.read();if(!left)draw();}catch(e){if(!left)status(String(e));}};
    if(one("#frStyle")){
      const sel=/** @type {HTMLSelectElement} */(one("#frStyle")),range=/** @type {HTMLInputElement} */(one("#frSize"));
      const colors=/** @type {HTMLSelectElement} */(one("#frTheme"));
      const preview=()=>{
        style=sel.value;size=Number(range.value);
        const enablePalette=paletteEnabled(), effective=palette || ctx.suggestTheme(style);
        colors.value=ctx.themes.some(t=>t.id===effective)?effective:"paper";
        colors.disabled=!enablePalette;one("#frThemeHint").hidden=enablePalette;
        const sizeLabel=size.toLocaleString("ru-RU")+" пикс.";
        one("#frSizeVal").textContent=sizeLabel;
        one("#frLookSummary").textContent=[sel.selectedOptions[0].textContent,enablePalette?colors.selectedOptions[0].textContent:"",sizeLabel].filter(Boolean).join(" · ");
        ctx.preview(one("#frPreview"),style,size,enablePalette?colors.value:"");
      };
      colors.onchange=()=>{palette=colors.value;preview();};
      sel.onchange=range.oninput=preview;preview();
    }
    sync();one("h3").focus({preventScroll:true});
  }
  one("#frSkip").onclick=()=>exit("");
  one("#frBack").onclick=()=>{if(!busy&&step>0){step--;draw();}};
  one("#frOk").onclick=async()=>{
    if(busy||(step===1&&(vault===null||(!vault&&!protection))))return;
    if(step<steps.length-1){step++;draw();return;}
    busy=true;sync();status("");
    let original="",note="";
    try{
      if(storage && target!=="keep"){
        const current=await storage.read();
        if(current.backend!==info?.backend || !known() || current.cleanup || (target==="sqlite"&&(current.protected||protectedNow())))
          throw Error("Состояние хранилища изменилось. Проверьте выбор формата ещё раз.");
        if(current.backend!==target){await storage.change(target);original=current.backend;}
      }
      if(!vault&&protection==="on"){await ctx.enable();vault=true;}
      if(!await ctx.save(route.id,style,size,paletteEnabled()?palette:""))throw Error("Не удалось сохранить выбор. Попробуйте ещё раз.");
      busy=false;exit(route.id);
    }catch(e){
      try{vault=await ctx.refreshVault();}catch{vault=null;}
      if(storage){
        if(original && vault===false)try{
          const now=await storage.read();
          if(now.backend!==target || now.protected || now.cleanup)throw Error();
          await storage.change(original);
          note=" Исходный формат журнала восстановлен.";
        }catch{note=" Не удалось подтвердить откат. Проверьте фактический формат журнала в настройках.";}
        try{info=await storage.read();}catch{info=null;}
        if(!known()||target==="sqlite"&&storageLocked())target="keep";
      }
      if(vault===null || (!vault&&protection==="on"&&storage&&(!known()||info?.backend==="sqlite"||info?.cleanup))){protection="";step=1;}
      busy=false;draw();status(String(e)+note+(vault&&protection==="on"?" Шифрование уже включено и сохранено.":""));
    }
  };
  draw();
}
