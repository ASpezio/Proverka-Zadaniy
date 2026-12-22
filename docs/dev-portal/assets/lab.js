'use strict';
(()=>{ 
 const lab=document.querySelector('#lab'); if(!lab)return;
 const q=(sel)=>lab.querySelector(sel);
 const rows=Array.from(lab.querySelectorAll('[data-lab-row]'));
 const phases=Array.from(lab.querySelectorAll('[data-lab-phase]'));
 const valuesA=[4,5,4],valuesB=[4,3,4],names=['A','B','C'];
 const play=q('[data-lab-play]'),stepBtn=q('[data-lab-step]'),fail=q('[data-lab-fail]'),resetBtn=q('[data-lab-reset]'),log=q('[data-lab-log]'),feedback=q('[data-lab-feedback]'),progress=q('#pv-lab-progress');
 let n=0,running=false,failed=false,timer=null,seq=0;
 function say(text){feedback.textContent=text}
 function event(text){seq++;const li=document.createElement('li'),time=document.createElement('time');time.textContent='00:'+String(seq).padStart(2,'0');li.append(time,document.createTextNode(' '+text));log.append(li);while(log.children.length>8)log.firstElementChild.remove();log.scrollTop=log.scrollHeight;}
 function stop(){running=false;if(timer!==null){clearTimeout(timer);timer=null}}
 function update(){
  lab.dataset.labRunning=String(running);
  const a=Math.min(n,3),b=Math.max(0,n-3);
  q('[data-lab-count="1"]').textContent=a+'/3';q('[data-lab-count="2"]').textContent=b+'/3';
  progress.value=n;progress.textContent=n+' из 6';q('[data-lab-percent]').textContent=Math.round(n/6*100)+'%';
  phases.forEach((p,i)=>{p.dataset.active=String(n<6&&(i===0?n<3:n>=3));p.dataset.complete=String(i===0?n>=3:n>=6)});
  rows.forEach((r,i)=>{
   const A=r.querySelector('[data-lab-a]'),B=r.querySelector('[data-lab-b]'),s=r.querySelector('[data-lab-status]');
   const showA=n>i,showB=n>i+3;
   A.textContent=showA?valuesA[i]:'—';B.textContent=showB?valuesB[i]:'—';
   A.dataset.set=String(showA);B.dataset.set=String(showB);
   r.dataset.active=String(running&&n<6&&(n%3===i));
   if(showB){s.textContent=i===1?'На ручную проверку':'Мнения совпали';s.dataset.state=i===1?'review':'done'}
   else if(showA){s.textContent='Ответ сохранён';s.dataset.state='saved'}
   else{s.textContent='Ожидание';s.dataset.state='waiting'}
  });
  const mark=document.createElement('span');mark.setAttribute('aria-hidden','true');mark.textContent=running?'Ⅱ':n===6?'↻':'▶';play.replaceChildren(mark,document.createTextNode(running?' Пауза':n===6?' Повторить пример':n===0?' Запустить пример':' Продолжить'));
  stepBtn.disabled=running||n===6;fail.disabled=n<3||n===6||failed;
 }
 function tick(){
  if(n>=6){stop();update();return}
  if(failed){failed=false;event('resume_check: продолжение сохранённой очереди')}
  const model=n<3?1:2,i=n%3;
  n++;event('Модель '+model+' · работа '+names[i]+' · результат сохранён');
  if(n===3){event('Проход 1 завершён → начинается проход 2');say('Первый проход завершён. Все три ответа сохранены. Вторая модель не получит оценки первой.')}
  else if(n===6){event('Очередь завершена · работа B требует разбора');stop();say('Оба прохода закончились. У работы B расхождение в оценках. Итоговое решение остаётся за преподавателем.')}
  else{say('Сохранено '+n+' из 6 ответов. '+(model===2?'Вторая модель работает независимо.':'Одна и та же модель проверяет всю очередь.'))}
  update();
 }
 function loop(){if(!running)return;timer=setTimeout(()=>{timer=null;if(running){tick();if(running)loop()}},950)}
 function reset(){stop();n=0;seq=0;failed=false;log.replaceChildren();event('Очередь подготовлена');say('Пока ни одна модель не вызывалась. Запустите пример или пройдите очередь вручную.');update()}
 play.addEventListener('click',()=>{if(running){stop();event('Пауза: сохранённые результаты остаются');say('Прогон на паузе. Промежуточные результаты сохранены.');update();return}if(n===6)reset();running=true;update();loop()});
 stepBtn.addEventListener('click',()=>{if(!running)tick()});
 fail.addEventListener('click',()=>{if(fail.disabled)return;stop();failed=true;event('Сбой соединения с моделью 2');event('checkpoint.batch: первый проход сохранён');say('Смоделирован сбой на втором проходе. Нажмите «Продолжить» — сохранённый первый проход не повторится.');update()});
 resetBtn.addEventListener('click',reset);update();
})();
