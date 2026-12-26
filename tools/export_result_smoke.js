"use strict";
// Real exports in a temporary profile. Only shell launches are intercepted: do not
// launch Office, a browser or Explorer on the CI machine. Run from repository root.
const assert=require("node:assert/strict"), fs=require("node:fs"), os=require("node:os"), path=require("node:path");
const { chromium }=require("playwright"), servers=require("./audit_smoke_server")();
(async()=>{
  const temp=fs.mkdtempSync(path.join(os.tmpdir(),"export-result-"));
  const browser=await chromium.launch({executablePath:process.env.CHROMIUM || process.env.PV_CHROMIUM || undefined});
  try {
    const {api,base}=await servers.server(path.join(temp,"profile"));
    await api("set_settings",{settings:{onboarded:true,sound:false,animations:false,updates:{mode:"manual"}}});
    const group="Учебная группа",student="Учебный Студент",code="ПР1";
    await api("journal_topic",{group,code,topic:{subject:"Предмет",kind:"work"}});
    await api("journal_set",{group,code,student,grade:4});
    const page=await browser.newPage({viewport:{width:1140,height:740},reducedMotion:"reduce"});
    page.setDefaultTimeout(7500);
    const errors=[],launched=[];
    page.on("pageerror",e=>errors.push(String(e)));
    let denied=false;
    for(const action of ["open_path","open_url"])await page.route("**/api/"+action,route=>{
      const args=route.request().postDataJSON(); delete args.tz;
      launched.push({action,args});
      return route.fulfill(denied ? {status:400,json:{error:"Нет приложения для этого файла"}} : {json:{ok:true}});
    });
    const target=f=>path.join(temp,f), dialog=page.locator(".pg-veil");
    const result=async file=>{
      await dialog.locator("#pgOk").waitFor();
      assert.equal(await dialog.getByText(file,{exact:true}).count(),1,"Показан не сохранённый путь");
      await dialog.getByRole("button",{name:"Открыть",exact:true}).waitFor();
      await dialog.getByRole("button",{name:"Показать в папке"}).waitFor();
      assert.ok(fs.statSync(file).size>0,"Файл не записан");
    };
    const close=async()=>{await dialog.locator("#pgOk").click();await dialog.waitFor({state:"detached"});};
    const saveTo=file=>page.once("dialog",d=>file===null?d.dismiss():d.accept(file));
    await page.goto(base);
    assert.equal(await page.locator(".rail-foot #docsBtn").count(),0);
    await page.click("#setBtn");
    const about=page.locator("#drawer.on #sAbout");
    await about.getByRole("heading",{name:"О программе",exact:true}).waitFor();
    await Promise.all([page.waitForResponse(r=>r.url()===base+"/api/open_url"),
      about.getByRole("button",{name:"Документация",exact:true}).click()]);
    await page.click("#drawerClose");
    assert.deepEqual(launched.splice(0),[{action:"open_url",args:{url:"https://aspezio.github.io/Proverka-Zadaniy/"}}]);
    await page.click('[data-view="report"]');
    for(const fmt of ["docx","xlsx","csv"]){
      const file=target("Ведомость & 100%."+fmt);
      saveTo(file);await page.click('[data-exp="'+fmt+'"]');await result(file);
      if(fmt==="docx"){
        denied=true;await dialog.locator("#pgOpen").click();await dialog.getByRole("alert").waitFor();
        denied=false;await dialog.locator("#pgDir").click();await dialog.waitFor({state:"detached"});
        assert.deepEqual(launched.splice(0),[{action:"open_path",args:{path:file}},{action:"open_path",args:{path:file,select:true}}]);
      }else if(fmt==="xlsx"){
        await dialog.locator("#pgOpen").click();await dialog.waitFor({state:"detached"});
        assert.deepEqual(launched.splice(0),[{action:"open_path",args:{path:file}}]);
      }else await close();
    }
    saveTo(null);await page.click('[data-exp="xlsx"]');assert.equal(await dialog.count(),0);
    saveTo(target("нет такой папки/файл.docx"));await page.click('[data-exp="docx"]');
    await dialog.getByText("Не получилось",{exact:true}).waitFor();assert.equal(await dialog.locator("#pgOpen,#pgDir").count(),0);
    await close();
    await page.click('[data-view="journal"]');
    for(const fmt of ["xlsx","docx"]){
      await page.click('[data-jexp="'+fmt+'"]');
      const file=target("Группа."+fmt);
      saveTo(file);await page.click("#jeOk");await result(file);await close();
    }
    await page.click('[data-jexp="preview"]');
    for(const fmt of ["xlsx","docx"]){
      await page.click('[data-layout="'+fmt+'"]');
      const file=target("Из предпросмотра."+fmt);
      const button=page.locator('[data-save-layout="'+fmt+'"]');
      saveTo(file);await button.click();await result(file);
      await page.keyboard.press("Escape");await dialog.waitFor({state:"detached"});
      assert.ok(await page.locator(".jp").isVisible(),"Escape не должен закрыть предпросмотр");
      assert.ok(await button.evaluate(b=>b===document.activeElement),"Фокус не вернулся к кнопке скачивания");
    }
    // Эти действия раньше завершались одним исчезающим уведомлением.
    const saveAndClose = async (selector,name) => {
      const file = target(name); saveTo(file);
      await page.click(selector); await result(file); await close();
    };
    await page.goto(base); await page.click('[data-view="report"]');
    await saveAndClose("#defBtn","План.docx");
    await page.goto(base); await page.click('[data-view="journal"]'); await page.click("#jSched");
    await saveAndClose('[data-tpl="docx"]',"Шаблон.docx");
    await saveAndClose('[data-tpl="xlsx"]',"Шаблон.xlsx");
    await page.goto(base); await page.click("#lookBtn");
    await saveAndClose("#lkExport","Оформление.json");
    await page.click("#lkSample"); await saveAndClose("#lsSave","Пример.json");
    await page.goto(base); await page.click("#setBtn");
    await page.click("#bkNow");
    const backup = page.getByRole("dialog",{name:"Резервная копия"});
    await backup.getByRole("button",{name:"Открыть папку",exact:true}).waitFor();
    assert.equal(await backup.getByRole("button",{name:"Открыть",exact:true}).count(),0);
    assert.ok(fs.readdirSync(target("profile/backups")).length);
    await close();
    const external = target("Внешние копии");fs.mkdirSync(external);
    assert.ok(!await page.locator("#bkExtOff").isVisible());
    saveTo(external);await page.click("#bkExtPick");
    await backup.getByText("Локальный снимок и внешний файл резервной копии сохранены.").waitFor();
    const output = fs.readdirSync(external).find(f=>f.endsWith(".proverka"));
    assert.ok(output);await result(path.join(external,output));await close();
    // Исходный профиль, дата и все экспорты временные. Останавливаемся между
    // публикацией снимка и очисткой его предшественника, затем повторяем кнопкой.
    const manual = path.join(external,"Проверка заданий 000-архив семестра.proverka");
    fs.copyFileSync(path.join(external,output), manual);
    const dated = Array.from({length:5}, (_,i)=>path.join(external,`Проверка заданий 2000-01-0${i+1}.proverka`));
    for (const f of dated) fs.copyFileSync(manual,f);
    const keepSaved = page.waitForResponse(r=>r.url()===base+"/api/set_settings");
    await page.selectOption("#bkKeep","5"); await keepSaved;
    const day = /^Проверка заданий (\d{4}-\d{2}-\d{2})\.proverka$/u.exec(output)[1];
    const previous = target("profile/backups/."+day+"-previous");
    fs.cpSync(target("profile/backups/"+day),previous,{recursive:true});
    await page.click("#bkNow");
    await backup.getByText("Локальный снимок и внешний файл резервной копии сохранены.").waitFor();
    assert.ok(fs.statSync(manual).size>0,"Удалён именованный экспорт");
    assert.ok(!fs.existsSync(dated[0]) && dated.slice(1).every(f=>fs.existsSync(f)));
    assert.ok(!fs.existsSync(previous));
    await result(path.join(external,output)); await close();
    const off = page.getByRole("button",{name:"Не копировать",exact:true});
    await off.waitFor();
    // Если запись настроек отвергнута, ни UI, ни копирование не переключаются.
    const rejected = target("Отклонённая папка");
    let attempted = 0;
    const countBackup=req=>{if(req.url()===base+"/api/backup_now")attempted++;};
    page.on("request",countBackup);
    await page.route("**/api/set_settings",route=>route.fulfill({status:400,json:{error:"Тестовый отказ записи настроек"}}),{times:1});
    saveTo(rejected); await page.click("#bkExtPick");
    await page.getByText("Тестовый отказ записи настроек",{exact:false}).first().waitFor();
    assert.equal(await page.inputValue("#bkExt"),external); assert.equal(attempted,0);
    page.off("request",countBackup);
    await off.click(); await off.waitFor({state:"hidden"});
    assert.equal(await page.inputValue("#bkExt"),"");
    assert.equal((await api("state")).settings.backup.dir,"");
    await api("set_settings",{settings:{backup:{dir:target("несуществующая папка")}}});
    await page.click("#bkNow");
    await backup.getByText("Сохранено с предупреждением",{exact:true}).waitFor();
    await backup.getByRole("button",{name:"Открыть папку",exact:true}).waitFor();
    assert.match(await backup.innerText(),/Внешняя копия не создана/);await close();
    assert.deepEqual(errors,[]);
    console.log("OK: выгрузки ведомости, журнала, плана защиты, шаблонов, оформления и резервных копий; отмена, ошибки, путь/папка, Escape и документация");
  }finally{await browser.close();await servers.close();fs.rmSync(temp,{recursive:true,force:true});}
})().catch(e=>{console.error(e);process.exitCode=1;});
