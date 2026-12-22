'use strict';
// This is a walkthrough of checked-in, unmodified product captures, NOT an
// emulated grading client. Never render fictional UI, scores or model responses.
(()=>{
 const root=document.querySelector('#demo.native-tour');if(!root)return;
 const q=s=>root.querySelector(s),qa=s=>Array.from(root.querySelectorAll(s));
 // The natural-pixel boxes refer only to navigation that is actually visible in
 // the respective source PNG. Never make a grade/edit/export control "pretend" to run.
 const screens=[
  {id:'tasks',topic:'checking.html#checking-intake',group:'Подготовка',name:'Задания и ответы',alt:'ПР1 «Скидки и проценты»: наборы заданий, варианты, эталон ответов и рубрика.',caption:'Карточка ПР1 объединяет восемь вариантов, эталон ответов и рубрику. Следующий снимок показывает исходный документ задания.'},
  {id:'docview',topic:'checking.html#checking-formats',group:'Подготовка',name:'Файл задания',alt:'Просмотр документа ПР1: условие задачи о скидке, таблица исходных цен и варианты.',caption:'Оригинальный DOCX открыт во встроенном просмотрщике. Это отдельный сохранённый снимок: нажмите крестик в правом верхнем углу, чтобы вернуться к заданиям.'},
  {id:'works',topic:'checking.html#checking-intake',group:'Приём',name:'Работы студентов',alt:'Список присланных работ: файлы, группа, вариант и привязка к практической.',caption:'В одной строке видны файл, группа, вариант и задание. Переключитесь в раздел «Проверка» через настоящее левое меню на снимке.'},
  {id:'model',topic:'checking.html#checking-providers',group:'Модели',name:'Нейросеть и MCP',alt:'Экран «Нейросеть и MCP»: выбор поставщика модели и параметры подключения.',caption:'Здесь в настольной программе выбирают поставщика модели. Настройки на снимке недоступны для редактирования, никаких подключений сайт не выполняет.'},
  {id:'check',topic:'checking.html#checking-two-pass',group:'Проверка',name:'Проверка',alt:'Раздел «Проверка»: слева шаги программы, справа условия проверки и очередь из восьми учебных работ.',caption:'Условия проверки и очередь работ видны в одном окне. Нажмите «Ведомость» в левом меню снимка, чтобы увидеть результат.'},
  {id:'report',topic:'checking.html#checking-score',group:'Решение',name:'Итоговая ведомость',w:1520,h:1200,alt:'Ведомость: восемь проверенных работ, предлагаемые отметки и текстовые обоснования.',caption:'В четвёртой строке есть пометка «Нужен ваш взгляд». Нажмите эту строку: откроется подлинный снимок разбора того же ответа в тёмной теме.'},
  {id:'report-dark',topic:'checking.html#proof-source',group:'Решение',name:'Разбор спорной работы',w:1460,h:875,alt:'Карточка спорной работы Пряничкова Тихона: рубрика, основания, ошибки и решение преподавателя.',caption:'В карточке того же варианта видны предложение модели, баллы рубрики и неподтверждённая цитата. Крестик справа вверху возвращает к ведомости.'},
  {id:'journal',topic:'journal.html#journal-route',group:'Журнал',name:'Журнал группы',alt:'Журнал ИС-21 с оценками за практические работы, средними баллами и долгами.',caption:'На верхней панели нажмите «Статистика», а над таблицей выберите «Посещаемость». Обе области открывают подлинные снимки этих экранов.'},
  {id:'attendance',topic:'journal.html#journal-attendance',group:'Журнал',name:'Посещаемость',alt:'Журнал группы: таблица присутствия по датам занятий с плюсами и пропусками.',caption:'Посещения распределены по занятиям. Чтобы вернуться к практическим работам, нажмите вкладку «Оценки» над таблицей.'},
  {id:'stats',topic:'journal.html#journal-average',group:'Журнал',name:'Статистика журнала',alt:'Окно статистики учебной группы с распределением оценок, выводами и долгами по темам.',caption:'Это окно статистики той же учебной группы. Кнопка «Закрыть» внизу справа возвращает к журналу.'}
  ,{"id":"generator","name":"Генератор вариантов","w":1480,"h":1040,"alt":"Генератор: пять новых вариантов, с девятого номера, по выбранному образцу ПР1.","caption":"Пять вариантов продолжат нумерацию после существующих восьми. Отдельно выбирают опции и пожелания; сохранённое окно не генерирует новые документы.","topic":"checking.html#native-generator","group":"Подготовка"},
  {"id":"task-photo","name":"Задание с фото","w":1480,"h":1040,"alt":"Форма ПР2 с условием задачи о долях и дробях и введённым эталоном.","caption":"Условие и ответы вводятся отдельно. Вместо распознавания фотографии здесь в сохранённой форме видны уже подготовленные тексты; их нужно проверить до записи.","topic":"checking.html#native-task-photo","group":"Подготовка"},
  {"id":"subject-checks","name":"Предметные проверки","w":760,"h":1206,"alt":"Настройки предметной проверки ПР1: Excel, математические и программные задания.","caption":"В этом окне задают дополнительные проверяемые признаки. Для таблиц важны формулы и связи, для кода — выбранные проверки. Откройте оригинал для чтения всех полей.","topic":"checking.html#checking-formats","group":"Проверка"},
  {"id":"model-checkers","name":"Несколько моделей","w":1480,"h":1040,"alt":"Настройка двух проверяющих с выбором только спорных работ.","caption":"Реальный экран штатного devserver на пустом тестовом профиле. Указана область «только спорные — быстрее», но модели не назначены и проверка не запускалась.","topic":"checking.html#native-model-checkers","group":"Модели"},
  {"id":"passport","name":"Паспорт модели","w":1074,"h":938,"alt":"Паспорт модели на учебном наборе: показатели и результаты повторов.","caption":"Паспорт помогает оценить совпадение предложений модели с заранее размеченными работами и стабильность повторов. Цифры на снимке демонстрационные.","topic":"platform.html#native-passport","group":"Модели"},
  {"id":"mcplog","name":"Журнал MCP","w":1480,"h":1040,"alt":"Журнал запросов и ответов MCP, скорость учебной модели и сводка.","caption":"JSON-RPC показывает, какие материалы запрашивал проверяющий. Показатели скорости принадлежат учебному стенду и не являются бенчмарком оборудования.","topic":"checking.html#native-mcplog","group":"Проверка"},
  {"id":"competencies","name":"Матрица компетенций","w":960,"h":808,"alt":"Матрица компетенций ФГОС по учебной группе ИС-21.","caption":"Компетенции привязаны к результатам и критериям. В таблице видна доля освоения для студента и данные по группе; это демонстрационный пример.","topic":"journal.html#journal-model","group":"Журнал"},
  {"id":"look","name":"Оформление","w":1480,"h":1040,"alt":"Окно выбора стилей приложения: тетрадь, стекло, Windows 11 и другие.","caption":"Оформление меняет представление программы. На сохранённом снимке выбран стиль «Тетрадь»; переключатели внутри картинки не изменяют настройки.","topic":"start.html#start-practice-ui","group":"Интерфейс"}
 ];
 screens.push({id:'settings',name:'Настройки',topic:'start.html#start-app-settings',group:'Приложение',alt:'Панель настроек: режим работы, профиль производительности, анимации, одновременные проверки и чтение изображений.',caption:'Здесь выбирают модули приложения и нагрузку при проверке. На снимке раскрыты параметры производительности. Это сохранённый экран учебного стенда: он не меняет параметры компьютера.'});
 const ordered=['tasks','task-photo','generator','subject-checks','docview','works','model','model-checkers','passport','check','report','report-dark','mcplog','journal','attendance','competencies','stats','look','settings'];
 screens.sort((a,b)=>ordered.indexOf(a.id)-ordered.indexOf(b.id));
 const byId=new Map(screens.map((s,i)=>[s.id,{w:1480,h:1040,...s,i}]));
 const rail=['tasks','works','model','check','report','journal','mcplog'];
 const mainScreens=new Set(['tasks','works','model','model-checkers','check','report','journal','attendance','mcplog']);
 // x, y, width, height in ORIGINAL PNG pixels; never applied relative to a crop.
 const specials={
  tasks:[['task-photo',833,81,186,46,'Открыть сохранённый экран «Задание с фото»'],['generator',1028,81,205,46,'Открыть сохранённый экран генератора'],['subject-checks',373,835,165,34,'Открыть настройки предметной проверки']],
  generator:[['tasks',744,846,87,46,'Закрыть генератор и вернуться к заданию']],
  'task-photo':[['tasks',837,894,106,43,'Закрыть форму задания']],
  look:[['journal',1137,91,67,35,'Вернуться к предыдущему экрану']],
  settings:[['journal',1418,26,34,34,'Вернуться к предыдущему экрану']],
  competencies:[['journal',897,16,42,37,'Закрыть матрицу компетенций']],
  docview:[['tasks',1380,32,55,49,'Закрыть просмотр документа']],
  report:[['report-dark',347,772,1114,122,'Разобрать четвёртую работу, отмеченную «Нужен ваш взгляд»']],
  'report-dark':[['report',1397,19,38,43,'Закрыть карточку и вернуться к ведомости']],
  journal:[['stats',820,124,120,49,'Открыть статистику журнала'],['attendance',426,351,142,40,'Открыть посещаемость'],['competencies',635,399,152,34,'Открыть матрицу компетенций']],
  attendance:[['journal',346,350,77,40,'Вернуться к оценкам'],['stats',820,124,120,49,'Открыть статистику журнала']],
  stats:[['journal',1215,924,98,57,'Закрыть статистику и вернуться к журналу']]
 };
 const strip=q('[data-filmstrip]'), counter=q('[data-shot-count]'), gauge=q('[data-film-progress]'),motion=matchMedia('(prefers-reduced-motion: reduce)'),thumbs=new Map();
 const boards=qa('[data-shot-board]'),list=q('[data-shot-select]'),play=q('[data-shot-play]'),dialog=q('[data-shot-dialog]'),port=q('.native-zoomport'),scale=q('[data-native-scale]');
 const viewport=q('.native-viewport'),scroll=q('.native-scroll'),fit=q('[data-fit-sheet]');let backTo='journal',fitAll=false;
 function updateFrame(){
  const s=byId.get(id),cw=scroll.clientWidth,ch=scroll.clientHeight;
  if(!cw||!ch)return;
  // The unscaled source and the hotspots share one coordinate system.
  const sourceWidth=Math.min(cw,s.w),tall=sourceWidth*s.h/s.w>ch+1;
  fit.hidden=false;fit.disabled=!tall;fit.title=tall?'Переключить между полной шириной и видом целиком':'Весь снимок уже виден';fit.setAttribute('aria-pressed',String(tall&&fitAll));
  fit.textContent=fitAll?'По ширине':'Снимок целиком';
  viewport.style.setProperty('--shot-width',(fitAll?Math.min(sourceWidth,ch*s.w/s.h):sourceWidth)+'px');
  scroll.tabIndex=tall&&!fitAll?0:-1;
 }
 let id='check',playing=false,timer,one=false,progressAnimation;const stepMs=4600;
 for(const data of screens){
  const option=document.createElement('option');option.value=data.id;option.textContent=data.name;list.append(option);
  const s=byId.get(data.id),b=document.createElement('button');b.type='button';b.className='shot-thumb';b.dataset.thumb=s.id;b.setAttribute('aria-label','Показать экран «'+s.name+'»');
  const pic=document.createElement('span');pic.className='shot-thumb-pic';const img=new Image();img.src='assets/media/'+s.id+'.png';img.alt='';img.width=s.w;img.height=s.h;img.loading='lazy';img.decoding='async';pic.append(img);
  const label=document.createElement('span');label.className='shot-thumb-caption';const n=document.createElement('small');n.textContent=String(s.i+1).padStart(2,'0');const t=document.createElement('span');t.textContent=s.name;label.append(n,t);b.append(pic,label);strip.append(b);thumbs.set(s.id,b);
  b.addEventListener('click',()=>{stop();show(s.id)});
 }
 q('[data-filmrail]').hidden=false;
 strip.addEventListener('keydown',e=>{if(!['ArrowLeft','ArrowRight','Home','End'].includes(e.key))return;const el=e.target.closest('button[data-thumb]');if(!el)return;e.preventDefault();stop();const i=byId.get(el.dataset.thumb).i;const next=e.key==='Home'?0:e.key==='End'?screens.length-1:Math.max(0,Math.min(screens.length-1,i+(e.key==='ArrowRight'?1:-1)));show(screens[next].id);thumbs.get(screens[next].id).focus({preventScroll:true})});

 q('[data-native-controls]').hidden=false;q('.native-shortcuts').hidden=false;if(dialog?.showModal)q('[data-enlarge]').hidden=false;
 function stop(){clearTimeout(timer);playing=false;progressAnimation?.cancel();gauge.style.transform='scaleX(0)';play.setAttribute('aria-pressed','false');play.textContent='Автопоказ'}
 function allLinks(s){
  const res=[];if(mainScreens.has(s.id)){
   rail.forEach((dest,i)=>{if(s.id!==dest&&!(s.id==="attendance"&&dest==="journal"))res.push([dest,10,129+50*i,232,46,'Открыть раздел «'+byId.get(dest).name+'»'])})
  }
  if(mainScreens.has(s.id)){
   res.push(['look',16,s.h-204,220,42,'Открыть оформление приложения'],['settings',16,s.h-153,220,42,'Открыть настройки приложения']);
  }
  const overlay=(specials[s.id]||[]).map(link=>(s.id==='settings'||s.id==='look')?[backTo,...link.slice(1)]:link);
  return res.concat(overlay);
 }
 function drawHotspots(board,s){
  const layer=board.querySelector('[data-shot-hotspots]');layer.replaceChildren();
  for(const [to,x,y,w,h,label] of allLinks(s)){
   const a=document.createElement('button');a.type='button';a.className='capture-link';a.dataset.shotTo=to;a.title=label;a.setAttribute('aria-label',label);
   a.style.left=(100*x/s.w)+'%';a.style.top=(100*y/s.h)+'%';a.style.width=(100*w/s.w)+'%';a.style.height=(100*h/s.h)+'%';
   a.addEventListener('click',()=>{stop();show(to);const next=board.querySelector('[data-shot-hotspots] button');if(next&&document.activeElement===document.body)next.focus({preventScroll:true})});layer.append(a)
  }
 }
 // Hold the previous decoded photograph until its successor is ready. This
 // avoids a blank wipe and a jump when narrow panels replace a full workspace.
 function holdFrame(active){
  viewport.querySelector('.native-transition')?.remove();
  if(!active||motion.matches||!viewport.animate||dialog.open)return null;
  const old=scroll.querySelector('[data-shot-image]'),r=old.getBoundingClientRect(),v=viewport.getBoundingClientRect();
  if(!old.complete||!old.naturalWidth||v.bottom<0||v.top>innerHeight)return null;
  const ghost=old.cloneNode(false);ghost.removeAttribute('data-shot-image');ghost.className='native-transition';ghost.alt='';ghost.setAttribute('aria-hidden','true');
  Object.assign(ghost.style,{left:(r.left-v.left)+'px',top:(r.top-v.top)+'px',width:r.width+'px',height:r.height+'px'});viewport.append(ghost);return ghost;
 }
 function show(target){
  const changed=id!==target;
  if(!byId.has(target))return;
  const s=byId.get(target),direction=s.i>=byId.get(id).i?1:-1,previous=holdFrame(changed);
  if((target==='look'||target==='settings')&&id!==target&&id!=='look'&&id!=='settings'){backTo=mainScreens.has(id)?id:'journal'}
  id=target;list.value=id;
  if(changed){fitAll=false;scroll.scrollTop=0;scroll.scrollLeft=0;}
  qa('[data-shot-shortcut]').forEach(b=>b.setAttribute('aria-pressed',String(b.dataset.shotShortcut===id)));
  qa('[data-shot-title]').forEach(n=>n.textContent=s.name);
  q('[data-shot-caption]').textContent=s.caption; q('[data-shot-detail]').href=s.topic;
  counter.textContent=String(s.i+1).padStart(2,'0')+' / '+String(screens.length).padStart(2,'0');
  thumbs.forEach((b,key)=>{if(key===id)b.setAttribute('aria-current','true');else b.removeAttribute('aria-current')});
  const active=thumbs.get(id);if(active){const offset=active.getBoundingClientRect().left-strip.getBoundingClientRect().left+strip.scrollLeft-(strip.clientWidth-active.offsetWidth)/2;strip.scrollTo({left:offset,behavior:changed&&!motion.matches?'smooth':'instant'})}
  qa('[data-shot-original]').forEach(a=>a.href='assets/media/'+s.id+'.png');
  for(const board of boards){
   const img=board.querySelector('img');board.dataset.shot=id;board.style.setProperty('--shot-native',s.w+'px');board.style.setProperty('--shot-ratio',String(s.w/s.h));
   img.width=s.w;img.height=s.h;img.alt=s.alt;img.src='assets/media/'+s.id+'.png';drawHotspots(board,s);
   board.getAnimations().forEach(a=>a.cancel());
   if(previous && scroll.contains(board)){
    img.decode().then(()=>{
     if(!previous.isConnected)return;
     if(motion.matches||id!==target){previous.remove();return}
     const fade=previous.animate([{opacity:1},{opacity:0}],{duration:270,easing:'ease-in-out',fill:'forwards'});
     fade.onfinish=fade.oncancel=()=>previous.remove();
     board.animate([{transform:'translateY('+direction*4+'px)'},{transform:'translateY(0)'}],{duration:270,easing:'cubic-bezier(.18,.7,.25,1)'});
    },()=>previous.remove());
   }
  }
  updateFrame();
  if(changed&&!matchMedia('(prefers-reduced-motion:reduce)').matches){
   const label=q('.native-head [data-shot-title]');if(label.animate)label.animate([{transform:'translateY(3px)',opacity:.6},{transform:'none',opacity:1}],{duration:170,easing:'ease-out'});
  }
  if(dialog.open&&one){port.scrollTop=0;port.scrollLeft=0}zoomCaption();
 }
 motion.addEventListener('change',()=>{if(motion.matches){stop();viewport.querySelector('.native-transition')?.remove();boards.forEach(b=>b.getAnimations().forEach(a=>a.cancel()));}});
 const observer=new ResizeObserver(updateFrame);observer.observe(scroll);
 fit.addEventListener('click',()=>{stop();fitAll=!fitAll;scroll.scrollTop=0;updateFrame();});
 qa('[data-shot-shortcut]').forEach(b=>b.addEventListener('click',()=>{stop();show(b.dataset.shotShortcut);}));
 function step(delta){const n=screens.length;show(screens[(byId.get(id).i+delta+n)%n].id)}
 function schedule(){if(!motion.matches&&gauge.animate){progressAnimation?.cancel();progressAnimation=gauge.animate([{transform:'scaleX(0)'},{transform:'scaleX(1)'}],{duration:stepMs,fill:'forwards',easing:'linear'})}timer=setTimeout(()=>{if(!playing)return;const i=byId.get(id).i;if(i===screens.length-1){stop();return}show(screens[i+1].id);schedule()},stepMs)}
 list.addEventListener('change',()=>{stop();show(list.value)});q('[data-shot-prev]').addEventListener('click',()=>{stop();step(-1)});q('[data-shot-next]').addEventListener('click',()=>{stop();step(1)});
 play.addEventListener('click',()=>{if(playing){stop();return}stop();playing=true;play.setAttribute('aria-pressed','true');play.textContent='Остановить';if(id===screens[screens.length-1].id)show(screens[0].id);schedule()});
 document.addEventListener('visibilitychange',()=>{if(document.hidden)stop()});
 function zoomCaption(){const s=byId.get(id);q('[data-native-zoom-caption]').textContent=(one?'Натуральный размер; прокручивайте снимок. ':'Снимок целиком. ')+s.w+' × '+s.h+' px.'}
 function setScale(value){one=value;port.classList.toggle('one-to-one',one);scale.setAttribute('aria-pressed',String(one));scale.textContent=one?'Вписать целиком':'Масштаб 1:1';zoomCaption()}
 q('[data-hot-guide]').addEventListener('click',e=>{const on=!root.classList.contains('show-links');root.classList.toggle('show-links',on);e.currentTarget.setAttribute('aria-pressed',String(on))});
 q('[data-enlarge]').addEventListener('click',()=>{stop();if(!dialog.open)dialog.showModal();setScale(true);port.scrollLeft=Math.round((port.scrollWidth-port.clientWidth)/2);port.scrollTop=0;port.focus({preventScroll:true})});
 scale.addEventListener('click',()=>{setScale(!one);if(!one){port.scrollLeft=0;port.scrollTop=0}});
 dialog.addEventListener('close',()=>setScale(false));
 dialog.addEventListener('keydown',e=>{if(one||e.altKey||e.ctrlKey||e.shiftKey||e.metaKey||!['ArrowLeft','ArrowRight'].includes(e.key))return;e.preventDefault();step(e.key==='ArrowRight'?1:-1)});
 show(id);
})();
