"use strict";
const $=id=>document.getElementById(id);
const TAURI=window.__TAURI__, ui=$("composer");
let thread=null, refs=[], attachments=[], pending=null, run=null, busy=false, querySeq=0, record=null, voiceRev=0, stt={url:"",model:"",has_api_key:false,mode:"api"}, draftMap=new Map(), devToken="", lastShell="";
let shellBusy=false, contextQueue=[], voiceProcessing=false, micState=0;
const presets={
 prepare:["Найди двусмысленности в условии/эталоне","Проверь структуру файла","Уточни инструкцию проверки"],
 review:["Почему снят балл по критериям?","Придумай вопрос для устной защиты","Смягчи формулировку отзыва"],
 global:["Помоги составить рубрику","Объясни критерии оценки","Предложи вопрос для защиты"]
};
let chatLayout="", moving=false, probeHost="";
async function probeIsolation(layout){
 if(probeHost===layout)return;probeHost=layout;
 // Проверяем только отказ оболочки для заведомо неизвестного метода без данных.
 // Диспетчер ядра вернул бы другую ошибку. Не читать даже тестовые профили.
 let denied=false;
 try{await TAURI.core.invoke("api",{method:"__pv_qa_empty_boundary_probe",payload:"{}"});}catch(e){denied=String(e)==="Команда недоступна";}
 const status=$("chatIsolation");status.hidden=false;
 status.textContent=denied?"Изоляция подтверждена: "+layout:"Ошибка изоляции: "+layout;
}
function previewOwner(){if(TAURI)return null;try{const p=window.parent===window?window.opener:window.parent;return p?.location.origin===location.origin?p:null;}catch(_){return null;}}
function setLayout(mode){
 if(!["docked","window"].includes(mode)||mode===chatLayout)return;
 chatLayout=mode;const dock=mode==="docked",b=$("dockChat");
 b.hidden=false;b.title=dock?"Открыть в отдельном окне":"Прикрепить к основному окну";b.setAttribute("aria-label",b.title);
 b.firstElementChild.textContent=dock?"↗":"↙";b.lastElementChild.textContent=dock?"Отделить":"Прикрепить";$("backToApp").hidden=!dock;
}
function previewSnapshot(){
 if(TAURI||!thread||run||busy||record||voiceProcessing||$("modal").open||shellBusy)return null;
 keepDraft();return {id:thread.id,drafts:[...draftMap],history:!$("history").hidden,query:$("historyQuery").value,
  scroll:$("messages").scrollTop,presets:!$("presets").hidden,start:ui.selectionStart,end:ui.selectionEnd};
}
async function toggleLayout(){
 if(moving)return;
 if(run||busy||record||voiceProcessing||$("modal").open){msg("Дождитесь ответа или завершите диктовку, затем перенесите диалог.");return;}
 const mode=chatLayout==="docked"?"window":"docked";
 moving=true;try{if(TAURI){const r=await api("place",{layout:mode});setLayout(r.layout);ui.focus();}else previewOwner()?.PreviewChat?.move(window,mode);}catch(e){err(e);}finally{moving=false;}
}
async function backToApp(){
 endVoice(true);
 if(TAURI)await api("back");else previewOwner()?.PreviewChat?.back(window);
}
$("dockChat").onclick=toggleLayout;$("backToApp").onclick=()=>backToApp().catch(err);
function el(tag,txt,cls){const node=document.createElement(tag);if(txt!=null)node.textContent=txt;if(cls)node.className=cls;if(tag==="button")node.classList.add("btn");if(tag==="select")node.classList.add("select");return node;}
function btn(txt,fn){const n=el("button",txt);n.addEventListener("click",fn);return n;}
function msg(s){$("status").textContent=String(s||"");}
function err(e){msg(String(e));}
async function api(method,payload={}){
 if(TAURI)return JSON.parse(await TAURI.core.invoke("chat_bridge",{method,payload:JSON.stringify(payload),session:window.__PV_CHAT_SESSION}));
 if(!devToken){const r=await fetch("/dev-session",{headers:{"X-Proverka-Client":"devserver"}});devToken=(await r.json()).token;}
 const r=await fetch("/api/"+method,{method:"POST",headers:{"X-Proverka-Session":devToken,"Content-Type":"application/json"},body:JSON.stringify(payload)});
 const j=await r.json();if(!r.ok||j.error)throw Error(j.error||"Ошибка сервера");return j;
}
function confirmUi(title,content,ok="Подтвердить",valid=null){
 return new Promise(resolve=>{
  $("modalTitle").textContent=title;$("modalBody").replaceChildren(content);$("modalOk").textContent=ok;
  const dialog=$("modal");
  function end(v){dialog.oncancel=null;dialog.close();resolve(v);}
  $("modalOk").onclick=()=>{if(!valid||valid())end(true);};$("modalCancel").onclick=$("modalClose").onclick=()=>end(false);
  dialog.oncancel=e=>{e.preventDefault();end(false);};dialog.showModal();
 });
}
function askText(title,text,ok){return confirmUi(title,el("p",text),ok);}
function keepDraft(){if(thread)draftMap.set(thread.id,{body:ui.value,refs:refs.slice(),attachments:attachments.slice()});}
function updateButtons(){
 $("send").disabled=busy||!!run||!thread||!!thread.archived||!!thread.detached||(!ui.value.trim()&&!attachments.length);
 $("stop").hidden=!run;$("newChat").disabled=!thread||busy||!!run;
 $("attach").disabled=!thread||busy||!!run||!!thread?.archived||!!thread?.detached;$("mentionButton").disabled=!thread||!!thread?.archived||!!thread?.detached;
 $("mic").disabled=!thread||busy||!!run||(!TAURI||!["windows","setup"].includes(speechMode(stt))&&micState!==1)||!!thread?.archived||!!thread?.detached;
 $("mic").title=speechMode(stt)==="setup"?"Настроить диктовку и выбрать микрофон":speechMode(stt)==="windows"?"Голосовой ввод Windows (Win+H), без сервера приложения":micState===1?"Диктовка (Ctrl+M)":micState===2?"Микрофон недоступен: защита WebView2 не активна":"Ожидание защиты микрофона";
 $("forkArchive").hidden=!(thread?.archived||thread?.detached);
 ui.readOnly=!thread||!!(thread.archived||thread.detached);
}
function modeName(mode){return {prepare:"Подготовка к проверке",review:"Обсуждение результата",global:"Свободный диалог"}[mode]||"Свободный диалог";}
function showContext(){
 $("mode").textContent=modeName(thread?.mode);
 $("refs").replaceChildren(...refs.map((r,i)=>{
  const chip=el("span",null,"chip");chip.append(el("b",r.label||({work:"Работа",assignment:"Задание",group:"Группа",student:"Студент"}[r.kind]||"Источник")+": "+r.id),
  ...((thread?.refs||[]).some(x=>x.kind===r.kind&&x.id===r.id&&x.group===r.group) && thread.mode!=="global"?[el("small","Контекст диалога")]:[btn("×",()=>{refs.splice(i,1);showContext();})]));return chip;
 }));
 $("attachments").replaceChildren(...attachments.map(a=>{
  const chip=el("span",null,"chip");chip.append(el("b",a.name||a.label||"Файл"),el("span",a.status==="error"?"Не прочитан":a.format||""),btn("Просмотр",async()=>{
   try{const p=await api("chat_attachment_preview",{thread_id:thread.id,id:a.id,attachment_id:a.id}); const d=el("div");if(/^image\/(jpeg|png|webp)$/.test(p.mime||"")&&p.b64){const img=el("img");img.alt=a.name||"Изображение";img.style.maxWidth="100%";img.src="data:"+p.mime+";base64,"+p.b64;d.append(img);}d.append(el("pre",p.excerpt||p.text||p.preview||(p.notes||[]).join("\n")||"Нет извлечённого текста"));await confirmUi("Материал для модели",d,"Готово");}catch(e){err(e);}
  }),btn("×",async()=>{try{if(a.draft)await api("chat_attach_remove",{thread_id:thread.id,id:a.id,attachment_id:a.id});attachments=attachments.filter(x=>x.id!==a.id);showContext();}catch(e){err(e);}}));return chip;
 }));
 $("presets").replaceChildren(...(presets[thread?.mode]||presets.global).map(s=>btn(s,()=>{ui.setRangeText((ui.value?"\n":"")+s,ui.selectionStart,ui.selectionEnd,"end");ui.focus();updateButtons();})));
 updateButtons();
}
async function action(item,apply){
 const details=el("div");details.append(el("p",item.summary||"Подтвердите действие"));for(const row of item.rows||[])details.append(el("b",row.label||"Изменение"),el("pre","До: "+String(row.before??"—")+"\nПосле: "+String(row.after??"—")));
 if(!await confirmUi(item.title||"Предложение",details,apply?"Применить":"Отклонить"))return;
 await api(apply?"chat_action_confirm":"chat_action_reject",{thread_id:thread.id,action_id:item.action_id,revision:item.revision});
 await selectThread(thread.id,false);msg(apply?"Изменение применено":"Предложение отклонено");
}
async function editProposal(a){
 const box=el("div"),fields={};
 const names={grade:"Оценка",feedback:"Отзыв",instruction:"Инструкция проверки",title:"Название",task:"Условие задания",key:"Эталон ответа"};
 for(const [key,value] of Object.entries(a.values||{})){
  if(!["string","number","boolean"].includes(typeof value))continue;
  const label=el("label",names[key]||key,"form-field");const input=el(typeof value==="string"?"textarea":"input");if(typeof value==="number"){input.type="number";if(key==="grade"){input.min="2";input.max="5";input.step=".01";}}if(typeof value==="boolean"){input.type="checkbox";input.checked=value;}else input.value=String(value);label.append(input);box.append(label);fields[key]=[input,typeof value];
 }
 if(!Object.keys(fields).length)return;
 if(await confirmUi("Уточнить предложение",box,"Сформировать новый предпросмотр")){
  const changes=Object.fromEntries(Object.entries(fields).map(([k,[input,type]])=>[k,type==="number"?Number(input.value):type==="boolean"?input.checked:input.value]));
  await api("chat_action_edit",{thread_id:thread.id,action_id:a.action_id,revision:a.revision,changes});await selectThread(thread.id,false);
 }
}
// Completed messages are immutable until reloaded from the backend. Do not reparse
// every old answer for each streaming update.
const formattedMessages=new WeakMap();
function renderMessage(m){
 const user=m.role==="user", wrap=el("article",null,"message "+(user?"user":"assistant"));
 let rich=null;
 if(!user){rich=formattedMessages.get(m)||ChatMarkdown.render(m);if(m.status==="done")formattedMessages.set(m,rich);}
 wrap.append(el("div",user?"Вы":"Модель • "+(m.status==="cancelled"?"Остановлено":m.status==="error"?"Ошибка":"Ответ"),"who"),rich?.body||el("div",m.body||"", "body"));
 if(m.kind==="assignment_draft"&&m.draft){const d=el("section",null,"proposal");const text=[m.draft.title,"Условие:",m.draft.task,"Эталон (для преподавателя):",m.draft.key].filter(x=>x!=null).join("\n\n");d.append(el("strong","Черновик задания · "+(m.draft.title||"")),btn("Открыть",()=>confirmUi("Черновик задания",el("pre",text),"Готово")),btn("Копировать",()=>navigator.clipboard.writeText(text).then(()=>msg("Черновик скопирован")).catch(err)));wrap.append(d);}
 if(m.attachments?.length){const d=el("small","Вложения: "+m.attachments.map(x=>typeof x==="string"?x:x.name||"Файл").join(", "));wrap.append(d);}
 if(m.usage){const n=m.usage.tokens_in,t=m.usage.tokens_out; if(n!=null||t!=null)wrap.append(el("small","Токены: "+(n??"—")+" → "+(t??"—")));}
 if(rich?.details)wrap.append(rich.details);
 for(const a of m.proposals||[]){
  const p=el("section",null,"proposal");p.append(el("strong",a.title||"Предложение"),el("p",a.summary||""));
  for(const row of a.rows||[]){p.append(el("b",row.label||"Изменение"),el("pre","До: "+String(row.before??"—")+"\nПосле: "+String(row.after??"—")));}
  if(a.status==="pending"){if(a.values)p.append(btn("Изменить",()=>editProposal(a).catch(err)));p.append(btn(/отзыв/i.test(a.title||"")?"Вставить в отзыв":/инструкци/i.test(a.title||"")?"Применить к инструкции":"Применить",()=>action(a,true).catch(err)),btn("Отклонить",()=>action(a,false).catch(err)));}
  else p.append(el("small",({applied:"Применено",rejected:"Отклонено",expired:"Устарело",superseded:"Заменено новым предложением",imported_read_only:"Только чтение"})[a.status]||a.status));wrap.append(p);
 }
 const directTransfer=!thread?.archived&&!thread?.detached&&["prepare","review"].includes(thread?.mode)&&!!thread?.owner?.work?.submission_id&&m.id&&m.role==="assistant"&&m.status==="done"&&m.kind==null&&String(m.body||"").trim()&&Array.isArray(m.transfer_targets)&&m.transfer_targets.length>0;
 if(directTransfer){
  const tools=el("div",null,"message-tools");
  const b=btn(thread.mode==="review"?"Вставить в отзыв":"Применить к инструкции задания",async()=>{
   if(busy||run)return;b.disabled=true;
   try{const id=thread.id;keepDraft();await api("chat_action_from_message",{thread_id:id,message_id:m.id});await selectThread(id,false);msg("Предложение подготовлено. Проверьте и подтвердите изменение отдельно.");}
   catch(e){err(e);}finally{b.disabled=false;}
  });
  b.title="Сначала показать редактируемое предложение; изменение не будет применено автоматически";tools.append(b);wrap.append(tools);
 }
 return wrap;
}
function drawMessages(extra){
 const box=$("messages");const oldScroll=box.scrollHeight-box.scrollTop-box.clientHeight;
 const ms=thread?.messages||[];
 if(!ms.length&&!extra){const div=el("section",null,"chat-empty");div.append(el("h1","Обсудим работу?","page-title"),el("p","Чат не выставляет оценки сам. Выберите источники, прикрепите документы или просто напишите вопрос."));box.replaceChildren(div);return;}
 box.replaceChildren(...ms.map(renderMessage),...(extra?[renderMessage(extra)]:[]));if(oldScroll<120||extra)box.scrollTop=box.scrollHeight;
}
async function selectThread(id,save=true){
 if(run||busy)return;
 if(id!==thread?.id&&(record||voiceProcessing)){endVoice(true);voiceProcessing=false;}
 if(save)keepDraft();
 const t=await api("chat_history_get",{thread_id:id});thread=t.thread||t;
 const prev=draftMap.get(thread.id),last=[...(thread.messages||[])].reverse().find(m=>m.role==="user");
 ui.value=prev?.body||"";refs=prev?.refs||[...(thread.refs||[])];for(const r of last?.refs||[])if(r.id&&r.status!=="removed"&&!refs.some(x=>x.kind===r.kind&&x.id===r.id&&x.group===r.group))refs.push(r);
 const used=new Set((last?.attachments||[]).map(x=>typeof x==="string"?x:x.id));
 attachments=prev?.attachments||[...(thread.attachments||[])].filter(a=>a.draft||used.has(a.id));
 if(thread.archived||thread.detached)msg("Архивный диалог: только чтение");
 pending=null;drawMessages();showContext();await historyList();
}
async function newThread(mode="global",rs=[]){
 if(run||busy)return;if(record||voiceProcessing){endVoice(true);voiceProcessing=false;}keepDraft();const t=await api("chat_history_new",{mode,refs:rs});thread=t.thread||t;refs=thread.refs||rs;attachments=thread.draft_attachments||[];ui.value="";drawMessages();showContext();await historyList();ui.focus();
}
async function historyList(){
 const j=await api("chat_history_list",{query:$("historyQuery").value});const rows=j.threads||[];
 $("threadList").replaceChildren(...rows.map(t=>{
  const row=el("div",null,"thread"+(t.id===thread?.id?" active":""));const select=btn(t.title||modeName(t.mode),()=>selectThread(t.id).catch(err));select.title=t.title||"";row.append(select,
  btn("✎",async()=>{const name=el("input",null,"input");name.value=t.title||"";name.maxLength=120;if(await confirmUi("Название диалога",name,"Сохранить")){await api("chat_history_rename",{thread_id:t.id,title:name.value.trim()});await historyList();}}),
  btn("×",async()=>{if(run||busy)return;if(await askText("Удалить диалог?","Удаляется история только этого разговора.","Удалить")){await api("chat_history_delete",{thread_id:t.id,confirmed:true});draftMap.delete(t.id);if(t.id===thread?.id)await newThread();else await historyList();}}));return row;
 }));
}
async function openContext(c){
 if(c.section==="history"){
  $("history").hidden=false;$("historyToggle").setAttribute("aria-expanded","true");await historyList();return;
 }
 if(c.section==="stt"){await configureStt();return;}
 const mode=c.mode||"global",incoming=c.refs||[];
 const matches=t=>t.mode===mode&&incoming.every(r=>(t.refs||[]).some(x=>x.kind===r.kind&&x.id===r.id&&(!r.group||x.group===r.group)));
 if(thread&&mode==="global")return; // ordinary reopen keeps active conversation
 if(thread&&matches(thread))return;
 const rows=(await api("chat_history_list")).threads||[];
 const same=rows.filter(matches);
 if(same.length){const d=el("div");d.append(el("p","Можно открыть сохранённый диалог с этим контекстом или создать новый."));const sel=el("select");let o=el("option","Новый диалог");o.value="";sel.append(o);for(const t of same){const o=el("option",t.title||"Диалог");o.value=t.id;sel.append(o);}d.append(sel);if(!await confirmUi("Выберите диалог",d,"Открыть"))return;if(sel.value){await selectThread(sel.value);return;}}
 else if(thread&&(ui.value.trim()||thread.messages?.length||attachments.length)){if(!await askText("Новый контекст","Текущий черновик сохранится отдельно. Открыть выбранную работу в новом диалоге?","Открыть"))return;}
 await newThread(mode,incoming);
}
const chatFontFaces=new Map();
async function updateChatFonts(fonts={}) {
  const wanted=new Set(Object.values(fonts));
  for(const [name,state] of chatFontFaces) if(!wanted.has(name)){if(state.face)document.fonts.delete(state.face);chatFontFaces.delete(name);}
  for(const [role,name] of Object.entries(fonts)){
    if(!["ui","head"].includes(role)||typeof name!=="string"||!name||chatFontFaces.has(name))continue;
    const state={};chatFontFaces.set(name,state);
    try {
      const res = TAURI ? await api("theme_font",{role}) : await previewOwner()?.previewChatFont(role);
      if(res.name!==name||!res.b64)continue;
      const face=new FontFace(name,Uint8Array.from(atob(res.b64),c=>c.charCodeAt(0)).buffer);
      await face.load();if(chatFontFaces.get(name)===state){document.fonts.add(face);state.face=face;}
    }catch(_){/* The selected family's local fallback remains available. */}
  }
}
function useShellTheme(t) {
  const key=JSON.stringify(t||null);if(key===lastShell)return;
  lastShell=key;ChatAppearance.apply(t);void updateChatFonts(t?.fonts);
}
async function shellTick(){
 if(!TAURI){
  if(shellBusy)return;shellBusy=true;try{const owner=previewOwner(),s=owner?.PreviewChat?.poll(window);
   useShellTheme(owner?.currentChatTheme?.());setChatSoundSettings(owner?.previewChatSoundSettings?.());
   if(s){setLayout(s.layout);contextQueue.push(...s.contexts);if(contextQueue.length&&!run&&!busy&&!$("modal").open)await openContext(contextQueue.shift());}
  }finally{shellBusy=false;}return;
 }
 if(shellBusy)return;shellBusy=true;
 try{
  const s=await api("shell");setLayout(s.layout);if(s.close_requested){await closeChat();return;}if(s.probe_isolation)await probeIsolation(s.layout);if(micState!==s.mic_state){micState=s.mic_state??0;updateButtons();if(micState===2&&!["windows","setup"].includes(speechMode(stt))){ $("mic").textContent="Микрофон недоступен";msg("Микрофон недоступен: защита WebView2 не установлена. Можно писать текстом.");}else if(micState===1||["windows","setup"].includes(speechMode(stt)))$("mic").textContent="🎙 Микрофон";}useShellTheme(s.theme);setChatSoundSettings(s.sound);
  contextQueue.push(...s.contexts||[]); if(contextQueue.length&&!run&&!busy&&!$("modal").open)await openContext(contextQueue.shift());
  if(s.has_drop&&thread&&!thread.archived&&!thread.detached&&!run&&!busy){const r=await api("take_drop",{thread_id:thread.id});await acceptFiles(r.attachments||[]);}
 }catch(e){err(e);}finally{shellBusy=false;}
}
async function send(){
 if(record||voiceProcessing){msg("Сначала завершите или отмените диктовку.");return;}
 if(!thread||thread.archived||thread.detached||run||busy||(!ui.value.trim()&&!attachments.length))return;
 busy=true;updateButtons();
 try{
  const submitted=ui.value;const body=submitted.trim()||"Изучи прикреплённые материалы.";const ids=attachments.map(a=>a.id);
  const plan=await api("chat_prepare_send",{thread_id:thread.id,body,refs,attachments:ids,forget_refs:true});pending=plan;
  $("model").textContent=(plan.provider||"Модель")+" · "+(plan.model||"")+(plan.off_device?" · Вне ПК":" · Локально");
  let confirmed=false,remember=false;
  // Older engines do not return review_required: always show the preview in that case.
  if(plan.review_required!==false){
   const content=el("div"),choice=el("input"),label=el("label"),description=el("p");
   choice.type="checkbox";choice.id="rememberSendScope";choice.checked=false;
   label.htmlFor=choice.id;label.append(choice,document.createTextNode(plan.plain_local?" Не спрашивать для этой локальной модели в свободных диалогах без источников":" Не спрашивать для этой модели и этих материалов в этом диалоге"));
   const destination=[plan.provider,plan.model,plan.origin].filter(Boolean).join(" · ");
   description.textContent=plan.plain_local?"Это касается ваших следующих вопросов и истории беседы. Файл, @источник или другая модель потребуют проверки.":"Новые вопросы и история с теми же материалами пойдут без этого окна. Новый файл, изменение источника, адреса или модели потребует проверки.";
   content.append(el("p",plan.off_device?"Текст уйдёт за пределы ПК. Проверьте, что можно передать.":"Состав сообщения для локальной модели:"),el("strong",destination),el("p",(plan.notes||[]).join("\n")),label,description,el("small","Вернуть проверку: История → Всегда проверять отправку."),el("pre",plan.preview||""));
   if(!await confirmUi("Перед отправкой",content,"Отправить")){await api("chat_plan_cancel",{plan_id:plan.plan_id}).catch(()=>{});pending=null;return;}
   confirmed=true;remember=choice.checked;
  }
  primeChatAudio();
  const j=await api("chat_send",{plan_id:plan.plan_id,confirm:confirmed,remember_scope:remember});run=j.run_id;if(ui.value===submitted)ui.value="";attachments=attachments.filter(a=>!ids.includes(a.id));pending=null;keepDraft();thread.messages=(thread.messages||[]).concat({role:"user",body});drawMessages({role:"assistant",body:"Ожидание ответа…"});showContext();msg("Ответ модели");playChatSound("sent");
  pollRun();
 }catch(e){err(e);playChatSound("error");}finally{busy=false;updateButtons();}
}
async function pollRun(){
 const id=run;if(!id)return;
 try{
  const j=await api("chat_run_get",{run_id:id});if(run!==id)return;
  $("tokens").textContent=j.usage?"Токены: "+(j.usage.tokens_in??"—")+" → "+(j.usage.tokens_out??"—"):"Токены: нет фактических данных";
  if(j.status==="running"){drawMessages({role:"assistant",body:j.body||"Ожидание ответа…"});setTimeout(pollRun,280);return;}
  // Refresh only the completed conversation, never the active composer.
  // While the model works the user may draft the next message and change @ references.
  const tid=thread.id;const loaded=await api("chat_history_get",{thread_id:tid});
  if(run!==id||thread?.id!==tid)return;thread=loaded.thread||loaded;run=null;pending=null;keepDraft();drawMessages();showContext();
  msg(j.status==="error"?(j.error||"Ошибка модели"):j.status==="cancelled"?"Остановлено":"Ответ готов");
  if(j.status==="done")playChatSound("finished");else if(j.status==="error")playChatSound("error");
  updateButtons();await historyList().catch(err);
 }catch(e){if(run===id){msg("Связь с моделью потеряна. Повторная проверка состояния…");setTimeout(pollRun,1600);}}
}
async function acceptFiles(rows){
 attachments.push(...rows);showContext();
 const tid=thread.id;
 for(const a of rows){if(!a.needs_pdf)continue;
  try{
   const p=await api("chat_attachment_preview",{thread_id:tid,attachment_id:a.id});
   if(!p.b64)continue;const bytes=Uint8Array.from(atob(p.b64),c=>c.charCodeAt(0));
   const pdfjs=await import("./vendor/pdf.min.js");pdfjs.GlobalWorkerOptions.workerSrc="./vendor/pdf.worker.min.js";
   const doc=await pdfjs.getDocument({data:bytes,isEvalSupported:false}).promise;let text="";
   try{for(let i=1;i<=Math.min(doc.numPages,100)&&text.length<120000;i++){const page=await doc.getPage(i);const c=await page.getTextContent();text+="\n[Страница "+i+"]\n"+c.items.map(x=>typeof x.str==="string"?x.str+(x.hasEOL?"\n":" "):"").join("");}}finally{await doc.destroy();}
   const out=await api("chat_attachment_pdf_text",{thread_id:tid,attachment_id:a.id,text:text.slice(0,120000)});
   if(thread.id===tid){attachments=attachments.map(x=>x.id===a.id?out:x);showContext();}
  }catch(e){msg("Не удалось извлечь текст PDF; доступный фрагмент сохранён");}
 }
}
ui.addEventListener("paste",async e=>{
 const file=[...(e.clipboardData?.items||[])].find(x=>x.kind==="file"&&x.type.startsWith("image/"))?.getAsFile();if(!file||!TAURI||!thread||run||busy)return;
 e.preventDefault();if(file.type!=="image/png"){msg("Из буфера поддерживается PNG; другие изображения прикрепите скрепкой");return;}try{const j=JSON.parse(await TAURI.core.invoke("chat_paste_image",new Uint8Array(await file.arrayBuffer()),{headers:{"x-thread-id":thread.id,"x-chat-generation":String(window.__PV_CHAT_SESSION)}}));await acceptFiles(j.attachments||[]);}catch(e){err(e);}
});
async function pick(){if(!TAURI){msg("Выбор файлов доступен в установленной программе");return;}try{const j=await api("pick_files",{thread_id:thread.id});await acceptFiles(j.attachments||[]);}catch(e){err(e);}}
async function entities(){
 const seq=++querySeq;try{const j=await api("chat_entities_search",{query:$("entityQuery").value});if(seq!==querySeq)return;$("entityList").replaceChildren(...(j.items||[]).map(r=>btn(r.label||r.id,()=>{if(!refs.some(x=>x.kind===r.kind&&x.id===r.id&&x.group===r.group))refs.push(r);$("mentions").hidden=true;ui.focus();showContext();})));}catch(e){err(e);}
}
function openMentions(){$("mentions").hidden=false;$("entityQuery").value="";$("entityQuery").focus();entities();}
function inputField(label,value,type="text"){const l=el("label",label,"form-field"),i=el("input",null,"input");i.type=type;i.value=value;l.append(i);return [l,i];}
// A WebView device ID belongs to this installation/origin. Never export it in a chat,
// send it to the speech provider, or persist the hardware name.
const micPreferenceKey="pv.chat.audio-input.v1";
function chosenMic(){try{return localStorage.getItem(micPreferenceKey)||"";}catch(_){return "";}}
function rememberMic(id){try{if(id)localStorage.setItem(micPreferenceKey,id);else localStorage.removeItem(micPreferenceKey);}catch(_){} }
function micConstraints(id){return {audio:id?{deviceId:{exact:id}}:true,video:false};}
function releaseTracks(stream){for(const track of stream?.getTracks()||[])track.stop();}
async function openMicInput(id){
 const stream=await navigator.mediaDevices.getUserMedia(micConstraints(id));
 // A named input is a strict choice. Refuse ambiguous/broken driver fallback.
 const track=stream.getAudioTracks()[0];
 if(!track||id&&track.getSettings?.().deviceId!==id){releaseTracks(stream);throw new DOMException("Устройство не подтверждено","OverconstrainedError");}return stream;
}
// Only acknowledge while the user-requested input is actually open. A denial,
// a closed dialog or a canceled start cannot turn an opt-in into a saved grant.
async function acknowledgeMic(arm){
 if(arm?.ticket)try{await api("mic_acquired",{ticket:arm.ticket});}
 catch(e){err("Доступ получен на этот раз, но разрешение не удалось запомнить: "+e);}
}
function speechMode(s){if(s.mode==="web")return "web";if(s.mode==="windows")return "windows";return s.url&&s.model?"api":"setup";}
function micProblem(e){
 const help={NotAllowedError:"Микрофон не разрешён. Проверьте разрешение окна и Windows → Параметры → Конфиденциальность и безопасность → Микрофон → Разрешить классическим приложениям доступ.",SecurityError:"Доступ к микрофону запрещён настройками Windows или WebView2.",NotFoundError:"Микрофон не найден. Подключите устройство и проверьте Параметры Windows → Система → Звук → Ввод.",NotReadableError:"Микрофон занят другим приложением или отключён. Освободите устройство и повторите.",OverconstrainedError:"Выбранный микрофон больше не доступен. В «Диктовке» выберите другое устройство или системный вход.",AbortError:"Подключение микрофона прервано. Проверьте устройство и повторите."};
 return help[e?.name]||e?.message||String(e);
}
function opt(sel,value,title){const o=el("option",title);o.value=value;sel.append(o);}
async function configureStt(){
 if($("modal").open)return;if(record||voiceProcessing){msg("Сначала завершите или отмените диктовку.");return;}
 if(TAURI){try{stt={...stt,...await api("chat_stt_get")};}catch(e){err(e);return;}}
 const micPref=TAURI?await api("mic_permission_get").catch(()=>null):null;
 const prefSection=el("div"),remember=el("input"),rememberLabel=el("label"," Запомнить разрешение на микрофон на этом компьютере");
 remember.type="checkbox";remember.id="rememberMicPermission";remember.checked=micPref?.remember===true;rememberLabel.prepend(remember);
 if(micPref){prefSection.append(rememberLabel,el("p","Первый запрос подтвердите в окне приложения. Потом микрофон будет включаться только по вашему нажатию. Чтобы снова спрашивать, снимите галочку и сохраните. Это не разрешение передавать звук; настройки Windows по-прежнему действуют."));}
 const d=el("div"),modeLabel=el("label","Как распознавать речь","form-field"),select=el("select");select.id="dictationMode";modeLabel.append(select);
 opt(select,"api","Сервис распознавания · диктовка по фразам");opt(select,"web","Web Speech · системный микрофон");opt(select,"windows","Запасной вариант · Win+H");select.value=speechMode(stt)==="setup"?"api":speechMode(stt);
 const osHelp=el("p","Без настройки сервера. Поставьте курсор в поле сообщения и нажмите Win+H. Распознавание выполняет Windows и может использовать интернет (Microsoft). Выберите вход в Параметры Windows → Система → Звук → Ввод. Остановка — кнопкой микрофона на панели Windows.");
 const webHelp=el("p","Web Speech сам выбирает микрофон и может передавать звук службе браузера; поддерживается не во всех версиях WebView2. Чтобы указать конкретный вход, выберите «Сервис распознавания».");
 const setup=el("div"),devLabel=el("label","Устройство ввода","form-field"),devices=el("select"),hint=el("p"),meter=el("meter");devices.id="dictationDevice";meter.min=0;meter.max=1;meter.value=0;meter.hidden=true;meter.setAttribute("aria-label","Уровень сигнала микрофона");hint.setAttribute("role","status");devLabel.append(devices);
 const refresh=btn("Показать микрофоны",e=>probe(false,e)),test=btn("Проверить микрофон · 3 сек",e=>probe(true,e));
 let ended=false,attempt=0,stream=null,ctx=null,timer=0,frame=0,busyProbe=false,listEpoch=0;
 function stopProbe(){attempt++;clearTimeout(timer);cancelAnimationFrame(frame);releaseTracks(stream);stream=null;if(ctx){ctx.close().catch(()=>{});ctx=null;}meter.hidden=true;busyProbe=false;refresh.disabled=test.disabled=false;}
 function safe(){return !ended&&select.value==="api";}
 async function list(id){
  const epoch=++listEpoch;let found=[];try{found=await navigator.mediaDevices?.enumerateDevices()||[];}catch(_){}if(ended||epoch!==listEpoch)return;
  devices.replaceChildren();opt(devices,"","Системный микрофон Windows");
  const inputs=found.filter(e=>e.kind==="audioinput"&&e.deviceId&&e.deviceId!=="default"&&e.deviceId!=="communications");
  for(const [i,e] of inputs.entries()) opt(devices,e.deviceId,e.label||"Микрофон "+(i+1));
  if(id&&!inputs.some(e=>e.deviceId===id))opt(devices,id,"Сохранённый микрофон (не виден сейчас)");
  devices.value=id;return inputs.length;
 }
 async function probe(level,event){
  if(!event?.isTrusted||event.currentTarget!==(level?test:refresh))return;
  if(!safe()||busyProbe)return;if(!TAURI||micState!==1||!navigator.mediaDevices?.getUserMedia){hint.textContent="Для проверки нужен доступ к микрофону в установленной программе.";return;}
  busyProbe=true;refresh.disabled=test.disabled=true;const id=++attempt;hint.textContent="Ожидаем разрешение на краткий доступ к микрофону…";
  try{
   const arm=await api("mic_arm",{action:level?"device-test":"device-list"});if(!safe()||id!==attempt)return;
   const fresh=await openMicInput(level?devices.value:"");
   if(!safe()||id!==attempt){releaseTracks(fresh);return;}stream=fresh;await acknowledgeMic(arm);if(!safe()||id!==attempt)return;
   const name=stream.getAudioTracks()[0]?.label||"Микрофон";const count=await list(devices.value);if(!safe()||id!==attempt)return;
   if(!level){hint.textContent=count?"Список обновлён. Выберите нужный микрофон.":"Доступный вход: "+name;stopProbe();return;}
   hint.textContent="Скажите несколько слов: "+name+". Звук не записывается и никуда не отправляется.";
   const Audio=window.AudioContext||window.webkitAudioContext;
   if(!Audio){stopProbe();hint.textContent="Устройство открылось: "+name+". Индикатор уровня недоступен.";return;}
   ctx=new Audio();const source=ctx.createMediaStreamSource(stream),analyser=ctx.createAnalyser();analyser.fftSize=256;source.connect(analyser);ctx.resume().catch(()=>{});
   const data=new Uint8Array(analyser.fftSize);let peak=0;meter.hidden=false;
   const sample=()=>{if(!safe()||id!==attempt)return;analyser.getByteTimeDomainData(data);let sum=0;for(const byte of data)sum+=((byte-128)/128)**2;const rms=Math.sqrt(sum/data.length);peak=Math.max(peak,rms);meter.value=Math.min(1,rms*3);frame=requestAnimationFrame(sample);};sample();
   timer=setTimeout(()=>{if(id!==attempt)return;stopProbe();hint.textContent=peak>0.004?"Сигнал получен: "+name+". Проверка окончена.":"Микрофон открылся, но сигнал очень тихий. Проверьте выключатель и уровень ввода в Windows.";},3000);
  }catch(e){if(id===attempt){stopProbe();hint.textContent=micProblem(e);}}
 }
 opt(devices,"","Системный микрофон Windows");if(chosenMic()){opt(devices,chosenMic(),"Сохранённый микрофон");devices.value=chosenMic();}
 const [l1,url]=inputField("Адрес сервиса распознавания",stt.url||""),[l2,model]=inputField("Модель распознавания",stt.model||""),[l3,key]=inputField("Новый ключ (не показываем сохранённый)","","password");url.placeholder="http://127.0.0.1:8000/v1/audio/transcriptions";model.placeholder="Имя модели на вашем сервере";key.placeholder=stt.has_api_key?"Ключ уже задан; оставьте пустым":"Если требуется сервисом";
 const clearLabel=el("label"," Удалить сохранённый ключ"),clear=el("input");clear.type="checkbox";clearLabel.prepend(clear);
 const clearDelivery=btn("Сбросить запомненный выбор передачи голоса",()=>{forgetDelivery();clearDelivery.textContent="Выбор сброшен. При следующей диктовке спросим снова.";clearDelivery.disabled=true;});
 const extra=el("details"),validation=el("p");extra.append(el("summary","Ключ доступа (если нужен)"),l3,clearLabel);validation.setAttribute("role","alert");
 setup.append(devLabel,refresh,test,meter,hint,el("p","Проверка ненадолго включает микрофон, но не сохраняет и не передаёт звук. Для диктовки нужна модель распознавания речи, не обычная текстовая модель."),l1,l2,extra,validation);
 function valid(){
  validation.textContent="";if(select.value!=="api")return true;
  const candidate=url.value.trim();let u;try{u=new URL(candidate);}catch(_){}
  if(!u||!candidate.endsWith("/audio/transcriptions")||/[@?#\r\n]/.test(candidate)||!(u.protocol==="https:"||u.protocol==="http:"&&["127.0.0.1","localhost","[::1]"].includes(u.hostname))){
   validation.textContent="Укажите полный HTTPS-адрес, заканчивающийся на /audio/transcriptions. Для сервера на этом ПК подойдёт HTTP на 127.0.0.1 или localhost.";url.focus();return false;
  }
  if(!model.value.trim()){validation.textContent="Введите имя модели, которую использует ваш сервис распознавания.";model.focus();return false;}return true;
 }
 function switchMode(){stopProbe();osHelp.hidden=select.value!=="windows";webHelp.hidden=select.value!=="web";setup.hidden=select.value!=="api";if(!setup.hidden)list(devices.value);}
 select.onchange=switchMode;devices.onchange=stopProbe;d.append(el("p","Выберите способ один раз. Нажмите микрофон, говорите и нажмите ещё раз для остановки. Локальный сервис добавляет текст по фразам с небольшой задержкой. Для внешнего сервиса вы выбираете, когда передавать звук."),modeLabel,osHelp,webHelp,prefSection,setup,clearDelivery);switchMode();
 const leave=()=>{ended=true;stopProbe();};window.addEventListener("pagehide",leave);document.addEventListener("pv-chat-hidden",stopProbe);
 try{if(await confirmUi("Диктовка и микрофон",d,"Сохранить",valid)){
   ended=true;stopProbe();const mode=select.value,p={mode,url:mode==="api"?url.value.trim():stt.url,model:mode==="api"?model.value.trim():stt.model};if(mode==="api"&&(clear.checked||key.value))p.api_key=clear.checked?"":key.value;
   const lastScope=speechScope(stt);stt=await api("chat_stt_set",p);if(speechScope(stt)!==lastScope||p.api_key!==undefined)forgetDelivery();if(micPref&&remember.checked!==micPref.remember)await api("mic_permission_set",{remember:remember.checked});if(mode==="api")rememberMic(devices.value);msg("Настройки диктовки сохранены");updateButtons();
  }}catch(e){err(e);}finally{leave();window.removeEventListener("pagehide",leave);document.removeEventListener("pv-chat-hidden",stopProbe);key.value="";}
}
// Only the selected receiving endpoint + model (or the explicit system Web Speech
// service) can reuse an opted-in speech choice on this installation.
const speechChoiceKey="pv.chat.voice-delivery.v1";
function speechScope(c){return JSON.stringify(c.mode==="web"?["web"]:[c.mode,c.url,c.model]);}
function savedDelivery(c){try{const p=JSON.parse(localStorage.getItem(speechChoiceKey));return p?.scope===speechScope(c)&&["live","batch"].includes(p.choice)?p.choice:"";}catch(_){return "";}}
function forgetDelivery(){try{localStorage.removeItem(speechChoiceKey);}catch(_){}}
function saveDelivery(c,choice){try{localStorage.setItem(speechChoiceKey,JSON.stringify({scope:speechScope(c),choice}));}catch(_){}}
function loopbackSpeech(c){try{const u=new URL(c.url);return u.hostname==="localhost"||u.hostname==="[::1]"||/^127\.\d+\.\d+\.\d+$/.test(u.hostname)&&u.hostname.split(".").every(n=>+n<=255);}catch(_){return false;}}
async function chooseDelivery(c){
 if(c.mode==="api"&&loopbackSpeech(c))return "live";
 const previous=savedDelivery(c);if(previous)return previous;
 const body=el("div"),remember=el("input"),label=el("label"," Запомнить мой выбор на этом компьютере");remember.type="checkbox";remember.id="rememberSpeechChoice";label.prepend(remember);
 const web=c.mode==="web",choice=el("select");choice.id="speechDelivery";
 if(web)body.append(el("p","Web Speech может сразу отправлять речь службе браузера. Промежуточный текст появится в черновике. Приложение не управляет тем, где система распознаёт речь."));
 else{
  body.append(el("p","Внешний сервис: "+c.url),el("p","Модель: "+c.model),el("p","В режиме живой диктовки короткие записи отправляются по мере речи, до остановки микрофона. Уже переданный звук отозвать нельзя."));
  const selectLabel=el("label","Когда отправлять звук","form-field");opt(choice,"live","Во время речи, по фрагментам");opt(choice,"batch","Только после остановки и отдельного подтверждения");selectLabel.append(choice);body.append(selectLabel);
 }
 body.append(label,el("p","Выбор можно сбросить в настройках диктовки. Отмена не включает микрофон."));
 if(!await confirmUi(web?"Передача голоса":"Как распознавать запись?",body,web?"Разрешить запись":"Начать в выбранном режиме"))return "";
 const chosen=web?"live":choice.value;if(remember.checked)saveDelivery(c,chosen);return chosen;
}
function resetVoiceButton(){$("mic").classList.remove("recording");$("mic").textContent="🎙 Микрофон";}
function voiceActive(r){return record===r&&!r.cancel&&r.rev===voiceRev&&thread?.id===r.tid;}
function finishVoice(r,status){
 if(record!==r)return;
 clearTimeout(r.timer);r.writer.close(!!r.speech&&!r.cancel);r.queue.length=0;record=null;voiceProcessing=false;resetVoiceButton();if(status)msg(status);updateButtons();
}
function endVoice(cancel){
 const r=record;if(!r){if(cancel)voiceRev++;return;}
 if(cancel){
  ++voiceRev;r.cancel=true;r.queue.length=0;r.capture?.stop(true);try{r.speech?.abort();}catch(_){}
  finishVoice(r,"Диктовка отменена. Распознанные фразы и ваши правки остались в черновике.");return;
 }
 if(r.stopping)return;
 r.stopping=true;voiceProcessing=true;clearTimeout(r.timer);$("mic").classList.remove("recording");$("mic").textContent="× Отменить распознавание";
 msg("Микрофон выключен. Распознаём окончание…");
 try{if(r.capture)r.capture.stop();else if(r.speech)r.speech.stop();else endVoice(true);}catch(e){endVoice(true);err(micProblem(e));}
}
// Serialize IPC even across a cancelled recording and an immediately opened new one.
let speechRequestTail=Promise.resolve();
async function consumeClips(r){
 if(r.draining||!voiceActive(r))return;
 r.draining=true;
 try{
  while(r.queue.length&&voiceActive(r)){
   const blob=r.queue.shift();
   if(!r.live&&!r.local&&!r.authorized){
    if($("modal").open){finishVoice(r,"Запись удалена без отправки: сначала закройте открытое окно.");return;}
    r.authorized=await askText("Передать запись на распознавание?","Микрофон уже выключен. Отправить эту запись на "+r.config.url+" · "+r.config.model+"? При отмене запись будет удалена без отправки.","Отправить запись");
    if(!voiceActive(r))return;
    if(!r.authorized){finishVoice(r,"Запись удалена без отправки");return;}
   }
   if(!r.stopping)msg("Идёт запись. Распознаём фрагмент… Текст появится в черновике.");
   const request=speechRequestTail.then(async()=>{
    if(!voiceActive(r))return;
    const data=new Uint8Array(await blob.arrayBuffer());if(!voiceActive(r))return;
    return JSON.parse(await TAURI.core.invoke("chat_transcribe",data,{headers:{"x-chat-generation":String(window.__PV_CHAT_SESSION),"x-chat-capture":String(r.epoch),"x-stt-url":r.config.url,"x-stt-model":r.config.model,"x-stt-mime":blob.type,"x-stt-consent":r.authorized?"yes":"no"}}));
   });
   speechRequestTail=request.then(()=>{},()=>{});const result=await request;
   if(!voiceActive(r))return;
   if(result?.text?.trim()){r.writer.insert(result.text);r.count++;}
   if(!r.stopping)msg("Идёт запись. "+(r.count?"Текст добавляется по фразам.":"Ждём следующую фразу.")+" Esc — отменить.");
  }
 }catch(e){if(voiceActive(r)){endVoice(true);err("Ошибка распознавания: "+(e.message||e)+". Уже распознанный текст сохранён в поле.");}return;}
 finally{r.draining=false;}
 if(voiceActive(r)&&r.finished)finishVoice(r,r.limit?"Запись остановлена: сервис не успевал за диктовкой. Все принятые фрагменты обработаны.":r.count?"Расшифровка готова":"Речь не распознана. Проверьте микрофон и повторите.");
}
async function mic(event){
 // Sample the real, specific user control synchronously. An awaited IPC /
 // consent dialog can legitimately lose transient browser user activation.
 const action=event?.isTrusted&&(event.type==="click"&&event.currentTarget===$("mic")?"record-button":event.type==="keydown"&&event.ctrlKey&&event.code==="KeyM"&&event.currentTarget===document?"record-shortcut":"");
 if(!action)return;
 if(!thread||thread.archived||thread.detached||run||busy||$("modal").open)return;
 if(record){endVoice(record.stopping||!(record.capture||record.speech));return;}
 if(!TAURI){msg("Диктовка доступна в установленном приложении");return;}
 if(speechMode(stt)==="setup"){await configureStt();return;}
 if(speechMode(stt)==="windows"){
  const ok=await askText("Голосовой ввод Windows","Сейчас приложение не записывает звук. Нажмите «Перейти к вводу», затем Win+H и говорите в микрофон, выбранный в Windows. Система распознаёт речь и может использовать сервис Microsoft. Полученный текст останется в черновике до вашей отправки.","Перейти к вводу");
  if(ok){ui.focus();msg("Нажмите Win+H для диктовки. Остановить — микрофоном на панели Windows.");}return;
 }
 if(micState!==1){msg("Защищённый доступ WebView2 не активен. Можно выбрать голосовой ввод Windows (Win+H).");return;}
 const tid=thread.id,config={...stt};
 if(config.mode==="web"&&!(window.SpeechRecognition||window.webkitSpeechRecognition)){msg("Web Speech недоступен в этом окне. В «Диктовке» выберите сервис распознавания или Win+H.");return;}
 const delivery=await chooseDelivery(config);
 if(!delivery||record||thread?.id!==tid||run||busy||thread.archived||thread.detached)return;
 const local=config.mode==="api"&&loopbackSpeech(config);
 const r={tid,config,rev:++voiceRev,live:delivery==="live",authorized:!local&&delivery==="live",local,queue:[],count:0,writer:ChatDictation.editor(ui,()=>ui.oninput())};
 record=r;$("mic").classList.add("recording");$("mic").textContent="■ Завершить";msg("Запрос микрофона…");
 try{
  const arm=await api("mic_arm",{action});if(!voiceActive(r))return;r.epoch=arm.capture_epoch;
  if(config.mode==="web"){
   const Speech=window.SpeechRecognition||window.webkitSpeechRecognition,sr=r.speech=new Speech();
   sr.lang="ru-RU";sr.continuous=true;sr.interimResults=true;
   sr.onaudiostart=()=>{if(voiceActive(r))acknowledgeMic(arm);};
   sr.onresult=e=>{if(voiceActive(r))r.writer.speech(e);};
   sr.onerror=e=>{if(voiceActive(r)){endVoice(true);err("Web Speech недоступен: "+e.error+". Попробуйте Win+H или сервис распознавания.");}};
   sr.onend=()=>{if(voiceActive(r))finishVoice(r,"Диктовка завершена. Распознанный текст остаётся в черновике.");};sr.start();
  }else{
   if(!navigator.mediaDevices?.getUserMedia||!window.MediaRecorder)throw Error("Микрофон недоступен в этом WebView");
   const stream=await openMicInput(chosenMic());if(!voiceActive(r)){releaseTracks(stream);return;}
   const mime=["audio/webm;codecs=opus","audio/ogg;codecs=opus","audio/mp4"].find(m=>MediaRecorder.isTypeSupported(m));
   if(!mime){releaseTracks(stream);throw Error("Нет поддерживаемого аудиокодека");}
   for(const track of stream.getAudioTracks())track.addEventListener("ended",()=>{
    if(voiceActive(r)&&!r.stopping){endVoice(true);msg("Микрофон отключён во время записи. Новых отправок не будет. Уже распознанный текст остаётся в черновике.");}
   },{once:true});
   r.capture=ChatDictation.capture(stream,mime,r.live,{
    enqueue(blob){if(voiceActive(r)){r.queue.push(blob);consumeClips(r);}},
    hasRoom(){return r.queue.length<3;},
    full(){r.limit=true;r.stopping=true;voiceProcessing=true;$("mic").classList.remove("recording");$("mic").textContent="× Отменить распознавание";msg("Сервис не успевает: микрофон выключен, заканчиваем оставшиеся фрагменты.");},
    done(){r.finished=true;consumeClips(r);},
    error(message){if(voiceActive(r)){endVoice(true);err(message);}}
   });
   acknowledgeMic(arm);
  }
  r.timer=setTimeout(()=>{if(voiceActive(r))endVoice(false);},ChatDictation.maxMs);
  msg(r.live?"Идёт запись. Текст появится по мере распознавания. Esc — отменить.":"Идёт запись. Звук не будет отправлен до остановки и подтверждения.");
 }catch(e){if(voiceActive(r)){endVoice(true);err(micProblem(e));}}
}
async function closeChat(){if(chatLayout==="docked")return backToApp();endVoice(true);if(run)try{await api("chat_cancel",{run_id:run});}catch(_){}if(TAURI)await api("close");else window.close();}
ui.oninput=()=>{keepDraft();updateButtons();if(!run)$("tokens").textContent="≈ "+Math.ceil(ui.value.length/3)+" токенов в тексте (без источников)";};ui.addEventListener("keydown",e=>{if(e.key==="@"&&!e.isComposing){e.preventDefault();openMentions();}});
$("send").onclick=send;$("stop").onclick=()=>{if(run)api("chat_cancel",{run_id:run}).then(()=>msg("Останавливаем…")).catch(err);};
$("forkArchive").onclick=async()=>{if(!thread||(!thread.archived&&!thread.detached)||run||busy)return;const d=el("div");const checkbox=el("input");checkbox.type="checkbox";const lab=el("label"," Скопировать только тексты прежних сообщений");lab.prepend(checkbox);d.append(el("p","Будет открыт новый свободный диалог. Источники и вложения не наследуются. Добавьте их вручную через @."),lab);if(!await confirmUi("Продолжить архивный диалог",d,"Создать новый"))return;try{const t=await api("chat_history_fork",{thread_id:thread.id,mode:"global",refs:[],copy_messages:checkbox.checked,confirmed:true});await selectThread(t.id||t.thread?.id);msg("Новый диалог создан; выберите источники при необходимости.");}catch(e){err(e);}};
$("newChat").onclick=()=>newThread().catch(err);$("historyToggle").onclick=()=>{$("history").hidden=!$("history").hidden;$("historyToggle").setAttribute("aria-expanded",String(!$("history").hidden));historyList().catch(err);};$("historyClose").onclick=()=>{$("history").hidden=true;$("historyToggle").setAttribute("aria-expanded","false");};
$("historyQuery").oninput=()=>historyList().catch(err);$("presetsToggle").onclick=()=>{$("presets").hidden=!$("presets").hidden;};
$("clearHistory").onclick=async()=>{if(run||busy)return;if(await askText("Очистить историю?","Все сохранённые диалоги будут удалены.","Очистить")){await api("chat_history_clear",{confirmed:true});draftMap.clear();await newThread();}};
$("resetSendReview").onclick=async()=>{try{await api("chat_send_trust_reset");msg("Теперь состав запроса показывается перед каждой отправкой.");$("resetSendStatus").textContent="Проверка включена для всех отправок.";}catch(e){err(e);}};
$("retention").onchange=()=>api("chat_prefs_set",{retention_days:+$("retention").value}).catch(err);$("exportChat").onclick=async()=>{if(!TAURI){msg("Экспорт доступен в программе");return;}const format=$("exportFormat").value,d=el("div"),check=el("input");check.type="checkbox";const lab=el("label"," Включить оригиналы прикреплённых файлов");lab.prepend(check);d.append(el("p","История может содержать персональные данные."));if(format==="json")d.append(lab);if(!await confirmUi("Экспорт диалога",d,"Выбрать файл"))return;try{const r=await api("pick_export",{thread_id:thread.id,format,include_files:check.checked});if(r&&Object.keys(r).length)msg("Экспорт завершён");}catch(e){err(e);}};
$("importChat").onclick=async()=>{if(run||busy||!TAURI)return;try{const p=await api("pick_import");if(!p.preview_token)return;const d=el("div");d.append(el("p","Диалогов в архиве: "+p.count));const mode=el("select");for(const [v,t] of [["merge","Добавить к истории"],["replace","Заменить всю историю"]]){const o=el("option",t);o.value=v;mode.append(o);}d.append(mode);if(await confirmUi("Импорт истории",d,"Импортировать")){if(mode.value==="replace"&&!await askText("Заменить всю историю?","Существующие диалоги будут удалены.","Заменить"))return;const r=await api("confirm_import",{preview_token:p.preview_token,mode:mode.value,confirmed:true});await historyList();await newThread();msg("Импортировано: "+r.imported);}}catch(e){err(e);}};
$("attach").onclick=pick;$("mentionButton").onclick=openMentions;$("entityQuery").oninput=entities;$("sttSettings").onclick=configureStt;$("mic").onclick=mic;
document.addEventListener("keydown",e=>{if(e.isComposing||e.repeat)return;if(e.ctrlKey&&e.key==="Enter"&&!$("modal").open){e.preventDefault();send();}else if(e.ctrlKey&&e.code==="KeyM"&&!$("modal").open){e.preventDefault();mic(e);}else if(e.key==="Escape"&&!$("modal").open){e.preventDefault();if(record)endVoice(true);else if(voiceProcessing){++voiceRev;voiceProcessing=false;msg("Результат распознавания будет отброшен");}else if(!$("mentions").hidden)$("mentions").hidden=true;else if(!$("history").hidden)$("history").hidden=true;else closeChat();}});
if(TAURI)Object.defineProperty(window,"PvChatHost",{value:Object.freeze({
 close:()=>closeChat().catch(err),hidden:()=>{endVoice(true);document.dispatchEvent(new Event("pv-chat-hidden"));}
})});
window.addEventListener("pagehide",()=>endVoice(true));
(async()=>{try{
 const p=await api("chat_prefs_get");
 if(TAURI)stt={...stt,...await api("chat_stt_get")};
 $("retention").value=String(p.retention_days??90);
 const saved=previewOwner()?.PreviewChat?.boot(window);
 if(saved){draftMap=new Map(saved.drafts);await selectThread(saved.id);$("historyQuery").value=saved.query;$("presets").hidden=!saved.presets;
  $("history").hidden=!saved.history;$("historyToggle").setAttribute("aria-expanded",String(saved.history));if(saved.history)await historyList();
  $("messages").scrollTop=saved.scroll;ui.setSelectionRange(saved.start,saved.end);
 }else{
  const list=await api("chat_history_list");const globalThread=list.threads?.find(t=>t.mode==="global");if(globalThread)await selectThread(globalThread.id);
  if(!TAURI){const c=new URLSearchParams(location.search).get("context");if(c)await openContext(JSON.parse(c));}
 }
 await shellTick();if(!thread)await newThread();if(!$("modal").open&&$("history").hidden)ui.focus();setInterval(shellTick,650);
}catch(e){err(e);}})();
