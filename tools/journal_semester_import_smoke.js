// Native devserver import dialog and post-import semester map; entirely synthetic workbook.
const { chromium }=require('playwright'),assert=require('node:assert/strict'),fs=require('fs'), os=require('os'),path=require('path');
(async()=>{
 const dir=fs.mkdtempSync(path.join(os.tmpdir(),'j231-e2e-')); const servers=require(process.cwd()+'/tools/audit_smoke_server')(); let browser;
 try {
 const file=path.join(dir,"fixture.xlsx");
 require("node:child_process").execFileSync(process.env.PYTHON || (process.platform==="win32"?"python":"python3"), ["-c", `
import sys, zipfile
from xml.sax.saxutils import escape
rows = [
 ["1 семестр 2026/2027",None,None,None,None,None,"2 семестр 2026/2027"],
 ["№","Студент","ПР1","Итоговый тест за семестр","Зачёт за семестр (+/-)",None,"ПР1","Дополнение","Итоговый тест за семестр","Зачёт за семестр (+/-)"],
 ["1","Иванова Анна","5","5","+",None,"3","4","5","-"]
]
sheet="<worksheet><sheetData>"
for i,row in enumerate(rows,1):
 sheet+=f'<row r="{i}">'
 for k,v in enumerate(row):
  if v is None:continue
  addr=f'{chr(65+k)}{i}'
  style=1 if addr=="D3" else 2 if addr=="I3" else 0
  sheet+=f'<c r="{addr}" s="{style}" t="inlineStr"><is><t>{escape(v)}</t></is></c>'
 sheet+='</row>'
with zipfile.ZipFile(sys.argv[1],"w",zipfile.ZIP_DEFLATED) as z:
 z.writestr("xl/workbook.xml", '<workbook xmlns:r="r"><sheets><sheet name="Журнал" sheetId="1" r:id="w"/></sheets></workbook>')
 z.writestr("xl/_rels/workbook.xml.rels", '<Relationships><Relationship Id="w" Target="worksheets/sheet.xml"/></Relationships>')
 z.writestr("xl/styles.xml", '<styleSheet><fills><fill/><fill><patternFill patternType="solid"><fgColor rgb="FFFFFF00"/></patternFill></fill><fill><patternFill patternType="solid"><fgColor rgb="FFC6EFCE"/></patternFill></fill></fills><cellXfs><xf fillId="0"/><xf fillId="1"/><xf fillId="2"/></cellXfs></styleSheet>')
 z.writestr("xl/worksheets/sheet.xml",sheet+'</sheetData><mergeCells><mergeCell ref="A1:E1"/><mergeCell ref="G1:J1"/></mergeCells></worksheet>')
`,file]);
 const {api,base}=await servers.server(dir);let group='Тест',subject='ИТ',student='Иванова Анна',first='1 семестр 2026/27',second='2 семестр 2026/27';
 const mut=async(target,params)=>{const p=await api("operation_preview",{target,params});return api("operation_apply",{target,params,revision:p.revision})};
 await api('set_settings',{settings:{onboarded:true,updates:{mode:"manual"}, animations:false}});
 await mut('journal_roster',{group,names:[student]});
 await api('journal_topic',{group,code:'Готовая работа',topic:{kind:"work",subject,semester:first}});
 await api('set_settings',{settings:{attestation_rules:{[subject]:{kind:"credit",academic_year:"2026/2027",semesters:[{semester:first},{semester:second}]}}}});
 browser=await chromium.launch();const page=await browser.newPage({viewport:{width:1350,height:910},reducedMotion:"reduce"});page.setDefaultTimeout(7500);let errors=[];page.on('pageerror',e=>errors.push(e.message));
 await page.goto(base);await page.locator('[data-view="journal"]').click();await page.locator('#jTopics').waitFor();
 page.once('dialog',d=>d.accept(file));await page.locator('#jImp').click();
 await page.locator('#jiSubject').selectOption(subject);
 const sem=page.locator('[data-ji-sem="Журнал!H2"]');await sem.waitFor();assert.equal(await sem.inputValue(),second);await sem.selectOption(first);
 await page.waitForFunction(()=>document.querySelector('[data-ji-sem="Журнал!H2"]')?.value==='1 семестр 2026/27');
 await page.locator('#jiOk').click();await page.locator('.ask-veil.on [data-a="1"]').click();await page.locator('#jiOk').waitFor({state:'detached'});
 const read=async()=> (await api('journal')).groups.find(g=>g.name===group);let g=await read();
 const grade=(g,s,term)=>{const t=g.topics.find(t=>(t.code_label||t.code)===s && t.semester===term);return t?g.students[0].cells[t.code]?.grade:undefined};
 assert.equal(grade(g,'ПР1',first),5);assert.equal(grade(g,'ПР1',second),3);
 assert.equal(grade(g,'Дополнение',first),4);assert.equal(grade(g,'Итоговый тест за семестр',first),undefined);assert.equal(grade(g,'Итоговый тест за семестр',second),5);
 const terms=()=>g.students[0].attestations[0].semesters;
 assert.equal(terms()[0].manual_credit,true);assert.equal(terms()[0].auto_test_grade,5);
 assert.equal(terms()[0].test_raw,null);assert.equal(terms()[1].result,"-");
 assert.equal(terms()[1].manual_minus,true);assert.equal(terms()[1].test_raw,5);
 await page.locator('#jSemesterMap').click();await page.locator('[data-jm-code="Дополнение"]').selectOption(second);await page.locator('#jmSave').click();await page.locator('#jmSave').waitFor({state:'detached'});
 g=await read();assert.equal(grade(g,'Дополнение',second),4);assert.equal(grade(g,'Дополнение',first),undefined);
 await page.locator('#jSemesterMap').click();await page.locator('[data-jm-code="ПР1"]').selectOption(second);await page.locator('#jmSave').click(); await page.getByText('оценки не перенесены',{exact:false}).last().waitFor();
 g=await read();assert.equal(grade(g,'ПР1',first),5);assert.equal(grade(g,'ПР1',second),3);assert.deepEqual(errors,[]);
 // App → XLSX → fresh target profile and UI → another XLSX. No local prefs leak between profiles.
 const out=path.join(dir,"свой.xlsx"),opts={format:"xlsx",path:out,group,f_subject:subject,
   sem_mode:"template",semesters:[first,second],parts:["grades","attendance"],cols:{num:false,custom:false},
   marks:{violation:false},att_labels:{"н":"Пропуск","у":"Уваж"},round_average:true,competencies:false,
   attendance_result:true,hide_semester_year:true,summary:false,final_round:"0.7",year_mode:"grades"};
 await api("journal_export",opts);
 const target=await servers.server(path.join(dir,"target"));const op=async(method,params)=>{
   const preview=await target.api("operation_preview",{target:method,params});
   return target.api("operation_apply",{target:method,params,revision:preview.revision});
 };
 await target.api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"}}});
 await op("journal_roster",{group,names:[student]});
 const tab=await browser.newPage({viewport:{width:1350,height:910},reducedMotion:"reduce"});tab.setDefaultTimeout(7500);
 await tab.goto(target.base);await tab.locator('[data-view="journal"]').click();tab.once("dialog",d=>d.accept(out));await tab.locator("#jImp").click();
 await tab.locator("#jiPreset").waitFor();assert.equal(await tab.locator("#jiPreset").isChecked(),false);
 await tab.locator("summary").filter({hasText:"Предмет или учебный год"}).click();
 await tab.locator("#jiSubjectName").fill(subject);await tab.locator("#jiSubjectName").press("Tab");
 await tab.getByText("Отметок без настроенного правила: 2.",{exact:false}).waitFor();await tab.locator("#jiPreset").check();
 await tab.locator("#jiOk").click();await tab.locator('.ask-veil.on [data-a="1"]').click();await tab.locator('#jiOk').waitFor({state:"detached"});
 // No policy or real test attempt invented: the same historical mark appears when the matching rule is set.
 assert.ok(!(await target.api("state")).settings.attestation_rules?.[subject]);
 await target.api("set_settings",{settings:{attestation_rules:{[subject]:{kind:"credit",academic_year:"2026/2027",semesters:[{semester:first},{semester:second}]}}}});
 const readTarget=async()=> (await target.api("journal")).groups.find(x=>x.name===group).students[0].attestations[0].semesters;
 let tt=await readTarget();assert.deepEqual(tt.map(t=>t.result),["+","-"]);assert.equal(tt[0].auto_test_grade,5);assert.equal(tt[0].test_raw,null);assert.equal(tt[1].test_raw,5);
 await tab.reload();await tab.locator('[data-view="journal"]').click();await tab.locator('[data-jexp="xlsx"]').click();
 for(const [selector,val] of [["#jeSkills",false],["#jeRoundAvg",true],["#jeAttendanceResult",true],['[data-jm="violation"]',false],['[data-jc="num"]',false],["#jeHideExportYear",true]])
   assert.equal(await tab.locator(selector).isChecked(),val,selector);
 assert.equal(await tab.locator("#jeRound").inputValue(),"0.7");assert.equal(await tab.locator('[data-al="н"]').inputValue(),"Пропуск");
 assert.equal(await tab.locator("#jeSemMode").inputValue(),"template");
 const copied=path.join(dir,"повторная.xlsx");tab.once("dialog",d=>d.accept(copied));
 await Promise.all([tab.waitForResponse(r=>r.url().endsWith("/api/journal_export")&&r.ok()),tab.click("#jeOk")]);
 require("node:child_process").execFileSync(process.env.PYTHON || (process.platform==="win32"?"python":"python3"),["-c",`
import sys,zipfile,xml.etree.ElementTree as ET
def comparison(path):
 with zipfile.ZipFile(path) as z:
  w=ET.fromstring(z.read("xl/workbook.xml")); assert len(w.findall(".//{*}sheet"))==1
  sheet=ET.fromstring(z.read("xl/worksheets/sheet1.xml")); styles=ET.fromstring(z.read("xl/styles.xml"))
  fills=styles.find("{*}fills"); xf=styles.find("{*}cellXfs")
  output=[]
  for row in sheet.findall(".//{*}row"):
   cells=row.findall("{*}c")
   def val(c): return "".join((t.text or "") for t in c.iter() if t.tag.rsplit("}",1)[-1] in ("t","v"))
   if any(val(c)=="Иванова Анна" for c in cells):
    for c in cells:
     v=val(c)
     if v not in ("+", "-", "5"):continue
     cl=fills[int(xf[int(c.get("s","0"))].get("fillId","0"))].find(".//{*}fgColor")
     output.append((v,cl.get("rgb","")[-6:] if cl is not None else ""))
  return output
a,b=map(comparison,sys.argv[1:]); assert a==b,(a,b); assert ("5","FFFF00") in a and ("5","C6EFCE") in a and ("-","F8CBAD") in a and ("+","C6EFCE") in a,a
`,out,copied]);
 const edit=(mark)=>target.api("journal_semester_credit",{group,student,subject,semester:second,academic_year:"2026/2027",mark});
 await edit("+");const cmd={group,import_subject:subject,path:out,grades:true,attendance:false,import_credits:true};
 let check=await target.api("journal_import_xlsx",{...cmd,dry:true});assert.equal(check.groups[0].credit_kept,1);
 await op("journal_import_xlsx",{...cmd,dry:false});assert.equal((await readTarget())[1].manual_credit,true);
 await op("journal_import_xlsx",{...cmd,dry:false,replace_credits:true});assert.equal((await readTarget())[1].manual_minus,true);
 await edit("");assert.equal((await readTarget())[1].manual_minus,false);assert.equal((await readTarget())[1].test_raw,5);
 console.log("PASS: real import dialog; manual +/−, blank, conflict preservation; yellow five not a raw score; real XLSX and settings round trip into new profile; scoped terms and collision rollback");
 }finally{await browser?.close();await servers.close();fs.rmSync(dir,{recursive:true,force:true})}
})().catch(e=>{console.error(e);process.exitCode=1;});
