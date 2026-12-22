'use strict';
// This is a walkthrough of checked-in, unmodified product captures, NOT an
// emulated grading client. Never render fictional UI, scores or model responses.
(()=>{
 const root=document.querySelector('#demo.native-tour');if(!root)return;
 const q=s=>root.querySelector(s),qa=s=>Array.from(root.querySelectorAll(s));
 // The natural-pixel boxes refer only to navigation that is actually visible in
 // the respective source PNG. Never make a grade/edit/export control "pretend" to run.
 const screens=[
  {id:'tasks',name:'Задания и ответы',alt:'ПР1 «Скидки и проценты»: наборы заданий, варианты, эталон ответов и рубрика.',caption:'Карточка ПР1 объединяет восемь вариантов, эталон ответов и рубрику. Следующий снимок показывает исходный документ задания.'},
  {id:'docview',name:'Файл задания',alt:'Просмотр документа ПР1: условие задачи о скидке, таблица исходных цен и варианты.',caption:'Оригинальный DOCX открыт во встроенном просмотрщике. Это отдельный сохранённый снимок: нажмите крестик в правом верхнем углу, чтобы вернуться к заданиям.'},
  {id:'works',name:'Работы студентов',alt:'Список присланных работ: файлы, группа, вариант и привязка к практической.',caption:'В одной строке видны файл, группа, вариант и задание. Переключитесь в раздел «Проверка» через настоящее левое меню на снимке.'},
  {id:'model',name:'Нейросеть и MCP',alt:'Экран «Нейросеть и MCP»: выбор поставщика модели и параметры подключения.',caption:'Здесь в настольной программе выбирают поставщика модели. Настройки на снимке недоступны для редактирования, никаких подключений сайт не выполняет.'},
  {id:'check',name:'Проверка',alt:'Раздел «Проверка»: слева шаги программы, справа условия проверки и очередь из восьми учебных работ.',caption:'Условия проверки и очередь работ видны в одном окне. Нажмите «Ведомость» в левом меню снимка, чтобы увидеть результат.'},
  {id:'report',name:'Итоговая ведомость',w:1520,h:1200,alt:'Ведомость: восемь проверенных работ, предлагаемые отметки и текстовые обоснования.',caption:'В четвёртой строке есть пометка «Нужен ваш взгляд». Нажмите эту строку: откроется подлинный снимок разбора того же ответа в тёмной теме.'},
  {id:'report-dark',name:'Разбор спорной работы',w:1460,h:875,alt:'Карточка спорной работы Пряничкова Тихона: рубрика, основания, ошибки и решение преподавателя.',caption:'В карточке того же варианта видны предложение модели, баллы рубрики и неподтверждённая цитата. Крестик справа вверху возвращает к ведомости.'},
  {id:'journal',name:'Журнал группы',alt:'Журнал ИС-21 с оценками за практические работы, средними баллами и долгами.',caption:'На верхней панели нажмите «Статистика», а над таблицей выберите «Посещаемость». Обе области открывают подлинные снимки этих экранов.'},
  {id:'attendance',name:'Посещаемость',alt:'Журнал группы: таблица присутствия по датам занятий с плюсами и пропусками.',caption:'Посещения распределены по занятиям. Чтобы вернуться к практическим работам, нажмите вкладку «Оценки» над таблицей.'},
  {id:'stats',name:'Статистика журнала',alt:'Окно статистики учебной группы с распределением оценок, выводами и долгами по темам.',caption:'Это окно статистики той же учебной группы. Кнопка «Закрыть» внизу справа возвращает к журналу.'}
 ];
 const byId=new Map(screens.map((s,i)=>[s.id,{w:1480,h:1040,...s,i}]));
 const rail=['tasks','works','model','check','report','journal'];
 // x, y, width, height in ORIGINAL PNG pixels; never applied relative to a crop.
 const specials={
  docview:[['tasks',1380,32,55,49,'Закрыть просмотр документа']],
  report:[['report-dark',347,772,1114,122,'Разобрать четвёртую работу, отмеченную «Нужен ваш взгляд»']],
  'report-dark':[['report',1397,19,38,43,'Закрыть карточку и вернуться к ведомости']],
  journal:[['stats',820,124,120,49,'Открыть статистику журнала'],['attendance',426,351,142,40,'Открыть посещаемость']],
  attendance:[['journal',346,350,77,40,'Вернуться к оценкам'],['stats',820,124,120,49,'Открыть статистику журнала']],
  stats:[['journal',1215,924,98,57,'Закрыть статистику и вернуться к журналу']]
 };
 const boards=qa('[data-shot-board]'),list=q('[data-shot-select]'),play=q('[data-shot-play]'),dialog=q('[data-shot-dialog]'),port=q('.native-zoomport'),scale=q('[data-native-scale]');
 let id='check',playing=false,timer,one=false;const stepMs=4600;
 for(const s of screens){const option=document.createElement('option');option.value=s.id;option.textContent=s.name;list.append(option)}
 q('[data-native-controls]').hidden=false;if(dialog?.showModal)q('[data-enlarge]').hidden=false;
 function stop(){clearTimeout(timer);playing=false;play.setAttribute('aria-pressed','false');play.textContent='Автопоказ'}
 function allLinks(s){
  const res=[];if(!['docview','stats','report-dark'].includes(s.id)){
   rail.forEach((dest,i)=>{if(s.id!==dest&&!(s.id==="attendance"&&dest==="journal"))res.push([dest,10,129+50*i,232,46,'Открыть раздел «'+byId.get(dest).name+'»'])})
  }
  return res.concat(specials[s.id]||[]);
 }
 function drawHotspots(board,s){
  const layer=board.querySelector('[data-shot-hotspots]');layer.replaceChildren();
  for(const [to,x,y,w,h,label] of allLinks(s)){
   const a=document.createElement('button');a.type='button';a.className='capture-link';a.dataset.shotTo=to;a.title=label;a.setAttribute('aria-label',label);
   a.style.left=(100*x/s.w)+'%';a.style.top=(100*y/s.h)+'%';a.style.width=(100*w/s.w)+'%';a.style.height=(100*h/s.h)+'%';
   a.addEventListener('click',()=>{stop();show(to);const next=board.querySelector('[data-shot-hotspots] button');if(next&&document.activeElement===document.body)next.focus({preventScroll:true})});layer.append(a)
  }
 }
 function show(target){
  const changed=id!==target;
  if(!byId.has(target))return;
  const s=byId.get(target);id=target;list.value=id;
  qa('[data-shot-title]').forEach(n=>n.textContent=s.name);
  q('[data-shot-caption]').textContent=s.caption;
  qa('[data-shot-original]').forEach(a=>a.href='assets/media/'+s.id+'.png');
  for(const board of boards){const img=board.querySelector('img');board.dataset.shot=id;img.width=s.w;img.height=s.h;img.alt=s.alt;img.src='assets/media/'+s.id+'.png';drawHotspots(board,s)}
  if(changed&&!matchMedia('(prefers-reduced-motion:reduce)').matches){
   const label=q('.native-head [data-shot-title]');if(label.animate)label.animate([{transform:'translateY(3px)',opacity:.6},{transform:'none',opacity:1}],{duration:170,easing:'ease-out'});
  }
  if(dialog.open&&one){port.scrollTop=0;port.scrollLeft=0}zoomCaption();
 }
 function step(delta){const n=screens.length;show(screens[(byId.get(id).i+delta+n)%n].id)}
 function schedule(){timer=setTimeout(()=>{if(!playing)return;const i=byId.get(id).i;if(i===screens.length-1){stop();return}show(screens[i+1].id);schedule()},stepMs)}
 list.addEventListener('change',()=>{stop();show(list.value)});q('[data-shot-prev]').addEventListener('click',()=>{stop();step(-1)});q('[data-shot-next]').addEventListener('click',()=>{stop();step(1)});
 play.addEventListener('click',()=>{if(playing){stop();return}stop();playing=true;play.setAttribute('aria-pressed','true');play.textContent='Остановить';show(screens[0].id);schedule()});
 document.addEventListener('visibilitychange',()=>{if(document.hidden)stop()});
 function zoomCaption(){const s=byId.get(id);q('[data-native-zoom-caption]').textContent=(one?'Натуральный размер; прокручивайте снимок. ':'Снимок целиком. ')+s.w+' × '+s.h+' px.'}
 function setScale(value){one=value;port.classList.toggle('one-to-one',one);scale.setAttribute('aria-pressed',String(one));scale.textContent=one?'Вписать целиком':'Масштаб 1:1';zoomCaption()}
 q('[data-hot-guide]').addEventListener('click',e=>{const on=!root.classList.contains('show-links');root.classList.toggle('show-links',on);e.currentTarget.setAttribute('aria-pressed',String(on))});
 q('[data-enlarge]').addEventListener('click',()=>{stop();setScale(false);if(!dialog.open)dialog.showModal()});
 scale.addEventListener('click',()=>{setScale(!one);if(!one){port.scrollLeft=0;port.scrollTop=0}});
 dialog.addEventListener('close',()=>setScale(false));
 dialog.addEventListener('keydown',e=>{if(one||e.altKey||e.ctrlKey||e.shiftKey||e.metaKey||!['ArrowLeft','ArrowRight'].includes(e.key))return;e.preventDefault();step(e.key==='ArrowRight'?1:-1)});
 show(id);
})();
