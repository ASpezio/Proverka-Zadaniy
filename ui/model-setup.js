// Проверяет черновик подключения. Существующие профили и активная модель
// не меняются, пока преподаватель не нажмёт последнюю кнопку.
function openModelSetup({stay=false} = {}) {
  const profiles = {
    ollama: {name:"Ollama", url:"http://localhost:11434", help:"Запустите Ollama и скачайте нужную модель. Мастер увидит установленные модели, но не скачивает их и не запускает установку."},
    openai: {name:"OpenAI", url:"https://api.openai.com/v1", help:"Создайте ключ API в кабинете OpenAI. Потребуется доступ к API и выбранной модели. Подписка на чат не заменяет ключ."},
    anthropic: {name:"Anthropic Claude", url:"https://api.anthropic.com", help:"Создайте ключ в Claude Console. Нужен доступ к API и выбранной модели, а не только к приложению Claude."}
  };
  const md = simpleModal("Подключить нейросеть", '<div id="msPanel"></div>', {width:620});
  const box = md.el.querySelector("#msPanel"), one = s => box.querySelector(s);
  let kind = "ollama", model = "", key = "", url = "", modelList = [], step = 1, passed = false, token = 0;
  const id = "setup-" + crypto.randomUUID();
  const local = () => kind === "ollama";
  const draft = () => ({id,kind,name:profiles[kind].name,base_url:url,api_key:key,model,local:local(),structured:local(),temperature:0.1,max_tokens:3000,num_ctx:local()?8192:100000,timeout_s:local()?600:180});
  const btn = (id,label,primary=false) => '<button class="btn '+(primary?"primary":"")+'" type="button" id="'+id+'">'+label+'</button>';
  function draw() {
    ++token;
    box.innerHTML = '<div class="eyebrow">Шаг '+step+' из 3</div>';
    if (step === 1) {
      box.insertAdjacentHTML("beforeend", '<h3>Где будет работать модель?</h3><div class="list">'+Object.entries(profiles).map(([k,p])=>'<button class="btn" type="button" data-profile="'+k+'">'+esc(p.name)+' · '+(k==="ollama"?"этот компьютер":"облако")+'</button>').join("")+'</div><p class="small muted">Отмена оставит текущие подключения без изменений.</p>');
      box.querySelectorAll("[data-profile]").forEach(b=>b.onclick=()=>{kind=b.dataset.profile;key="";url=profiles[kind].url;model="";modelList=[];passed=false;step=2;draw();});
    } else if (step === 2) {
      box.insertAdjacentHTML("beforeend", '<h3>'+esc(profiles[kind].name)+': подключение</h3><p>'+esc(profiles[kind].help)+'</p><label class="field"><span>Адрес API</span><input id="msUrl" class="input" '+(local()?"":"readonly")+'></label>'+(local()?'':'<label class="field"><span>Ключ API</span><input type="password" class="input" id="msKey" autocomplete="off" spellcheck="false"></label>')+'<p class="small muted">Запросит только список моделей. Файлы, фотографии и журнал не отправляются.</p><div class="section-actions">'+btn("msBack","Назад")+btn("msList","Получить модели",true)+'</div><p role="status" id="msStatus"></p>');
      one("#msUrl").value=url;if(!local())one("#msKey").value=key;
      one("#msList").onclick=async()=>{
        const status=one("#msStatus");key=one("#msKey")?.value.trim()||"";url=one("#msUrl").value.trim();
        if(local()){
          try { const u=new URL(url);if(!["http:","https:"].includes(u.protocol)||!["localhost","127.0.0.1","[::1]"].includes(u.hostname)||u.username||u.password||u.search||u.hash||u.pathname!=="/")throw Error();url=u.origin; }
          catch {status.textContent="Для локального профиля укажите адрес этого ПК и порт. Другой сервер можно добавить вручную.";return;}
        } else {url=profiles[kind].url;if(!key){status.textContent="Введите ключ API.";return;}}
        const t=++token;one("#msList").disabled=true;one("#msUrl").disabled=true;if(one("#msKey"))one("#msKey").disabled=true;status.textContent="Получаю список моделей…";
        try { const r=await api("list_models",{provider:draft()});if(t!==token||!md.el.isConnected)return;
          modelList=(r.models||[]).filter(n=>typeof n==="string"&&n.trim());if(!modelList.length)throw Error(local()?"Список пуст. Установите модель в Ollama и повторите.":"Нет доступных моделей. Проверьте права ключа.");
          model=modelList.includes(model)?model:modelList[0];step=3;passed=false;draw();
        } catch(e){if(t===token&&md.el.isConnected){status.textContent=String(e);one("#msList").disabled=false;one("#msUrl").disabled=false;if(one("#msKey"))one("#msKey").disabled=false;}}
      };
    } else {
      box.insertAdjacentHTML("beforeend", '<h3>Пробный вопрос</h3><label class="field"><span>Доступные модели</span><select id="msModel" class="input select">'+modelList.map(n=>'<option>'+esc(n)+'</option>').join("")+'</select></label><p class="small" id="msDestination"></p><p class="small muted">Тест отправит только «Ответь одним словом по-русски: готов?». В облаке запрос может тарифицироваться. Тест проверяет ответ на текст, не распознавание фото.</p><div class="section-actions">'+btn("msBack","Назад")+btn("msTest","Проверить ответ")+btn("msSave","Сохранить как основную",true)+'</div><p role="status" id="msStatus"></p>');
      const select=one("#msModel"), status=one("#msStatus"), save=one("#msSave");select.value=model;save.disabled=!passed;
      const describe=()=>{one("#msDestination").textContent=local()?"Адрес: "+url+". Для работы без облака выберите установленную локальную модель, а не облачную модель Ollama.":"Адресат: "+url+". При проверке работ материалы будут передаваться этому провайдеру по действующим настройкам приватности.";};
      describe();select.onchange=()=>{model=select.value;passed=false;save.disabled=true;status.textContent="";describe();};
      one("#msTest").onclick=async()=>{const t=++token;const test=one("#msTest");passed=false;save.disabled=true;test.disabled=select.disabled=true;status.textContent="Жду ответ модели…";
        try {const r=await api("test_provider",{provider:draft()});if(t!==token||!md.el.isConnected)return;passed=r.ok===true;status.textContent=passed?"Ответ модели: "+r.reply:String(r.error||"Модель не ответила.");save.disabled=!passed;}
        catch(e){if(t===token&&md.el.isConnected)status.textContent=String(e);}
        finally{if(t===token&&md.el.isConnected)test.disabled=select.disabled=false;}
      };
      save.onclick=async()=>{if(!passed||save.disabled)return;save.disabled=true;
        const p=draft();const ok=await saveSettings({providers:[...(settings().providers||[]),p],active_provider:p.id});key="";p.api_key="";
        if(ok){md.close();if(!stay)go("model");toast("Основная модель: "+model);}else {passed=false;step=2;draw();one("#msStatus").textContent="Не удалось сохранить. Проверьте подключение ещё раз.";}
      };
    }
    const back=one("#msBack");if(back)back.onclick=()=>{if(step===2)key="";step--;passed=false;draw();};
  }
  draw();
}
