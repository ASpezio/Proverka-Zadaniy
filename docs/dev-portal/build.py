#!/usr/bin/env python3
"""Build a static handbook with Python 3 (no third-party dependencies)."""
import argparse
import html
from html.parser import HTMLParser
import json
from pathlib import Path
import re
import shutil
import sys
import unicodedata
from urllib.parse import urlsplit, unquote

BASE = Path(__file__).resolve().parent
REPO = BASE.parent.parent
GH = "https://github.com/ASpezio/Proverka-Zadaniy"
BASELINE = "576d867f6ad0fc4b5e17ea50895e989214109783"
BASE_VERSION = "2.3.4"
BOOK = [
    ("05-start", "start", "Первый вклад", "С первого запуска до pull request", "Поднимите стенд, выберите первое изменение и подготовьте проверяемый pull request.", "book", "blue"),
    ("10-architecture", "architecture", "Архитектура", "Из чего состоит приложение", "Проследите путь вызова от интерфейса до ядра Rust и мест, где хранятся данные.", "layers", "green"),
    ("20-checking", "checking", "Проверка работ", "От файла до оценки", "Разберите импорт, рубрику, два прохода моделей и решение преподавателя.", "branch", "violet"),
    ("30-journal", "journal", "Журнал", "Как считается результат", "Различайте оценки, долги и аттестацию. Найдите правило, отвечающее за конкретное число.", "grid", "sienna"),
    ("40-platform", "platform", "Сборка и сопровождение", "От исходников до Windows", "Поднимите среду, выберите редакцию, запустите проверки и разберитесь со сбоями.", "terminal", "blue"),
]
ICONS = {
    "arrow": '<path d="M5 12h14m-6-6 6 6-6 6"/>', "up": '<path d="m6 18 12-12M6 6h12v12"/>',
    "left": '<path d="M19 12H5m7-7-7 7 7 7"/>', "menu": '<path d="M3 6h18M3 12h18M3 18h18"/>',
    "search": '<circle cx="10.5" cy="10.5" r="6.5"/><path d="m16 16 4.5 4.5"/>',
    "close": '<path d="m6 6 12 12M18 6 6 18"/>', "theme": '<circle cx="12" cy="12" r="8"/><path d="M12 4a8 8 0 0 1 0 16z" fill="currentColor" stroke="none"/>',
    "layers": '<path d="m12 3 10 5-10 5L2 8l10-5ZM3 12l9 5 9-5M3 16l9 5 9-5"/>',
    "branch": '<circle cx="5" cy="6" r="2"/><circle cx="19" cy="6" r="2"/><circle cx="12" cy="19" r="2"/><path d="M5 8v1a7 7 0 0 0 7 7v1m7-9v1a7 7 0 0 1-7 7"/>',
    "grid": '<rect x="3" y="3" width="18" height="18" rx="3"/><path d="M3 9h18M9 9v12m5-7 2 2 3-4"/>',
    "terminal": '<rect x="2.5" y="4" width="19" height="16" rx="3"/><path d="m6 9 3 3-3 3m6 0h5"/>',
    "copy": '<rect x="8" y="8" width="12" height="13" rx="2"/><path d="M16 8V5a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v10a2 2 0 0 0 2 2h3"/>',
    "book": '<path d="M3 4h6a4 4 0 0 1 3 2 4 4 0 0 1 3-2h6v15h-6a4 4 0 0 0-3 2 4 4 0 0 0-3-2H3zM12 6v14"/>',
    "git": '<path d="m8 7-5 5 5 5m8-10 5 5-5 5m-2-13-4 16"/>', "chev": '<path d="m8 5 7 7-7 7"/>',
}
def icon(name, cls=''):
    return '<svg class="icon '+cls+'" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">'+ICONS[name]+'</svg>'

E = html.escape
def topics(n):
    if 11 <= n % 100 <= 14: return f'{n} тем'
    form = 'тема' if n % 10 == 1 else 'темы' if n % 10 in (2,3,4) else 'тем'
    return f'{n} {form}'

def plain(s):
    return ' '.join(html.unescape(re.sub(r'<[^>]+>', ' ', s)).split())
def tpl(file, **kwargs):
    s = (BASE/'templates'/file).read_text(encoding='utf-8')
    for k,v in kwargs.items():
        s=s.replace('%%'+k+'%%',str(v))
    if re.search(r'%%[A-Z_]+%%',s): raise ValueError(f'Unresolved template token in {file}')
    return s
class Parser(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.records=[]; self.cur=None; self.heading=None; self.title=None; self.ids=set();self.links=[]
        self.bad=[];self.skip=0
    def handle_starttag(self,tag,attrs):
        a=dict(attrs)
        if any(k.lower().startswith('on') for k in a) or tag=='script':self.bad.append(tag)
        if 'id' in a:
            if a['id'] in self.ids:self.bad.append('duplicate ID: '+a['id'])
            self.ids.add(a['id'])
        if tag=='a' and 'href' in a:self.links.append(a['href'])
        if tag in ('svg','style'):self.skip+=1
        if tag in ('h1','h2'):
            self.cur={'head':'','id':a.get('id',''),'txt':[], 'tag':tag}
            self.records.append(self.cur)
            self.heading=tag
    def handle_endtag(self,tag):
        if tag in ('svg','style') and self.skip:self.skip-=1
        if self.heading==tag:
            self.cur['head']=' '.join(self.cur['head'].split())
            if tag=='h1':self.title=self.cur['head']
            self.heading=None
    def handle_data(self,data):
        if self.skip or self.cur is None:return
        if self.heading:self.cur['head']+=data
        else:self.cur['txt'].append(data)
def read_part(src):
    f=BASE/'content'/(src+'.html')
    text=f.read_text(encoding='utf-8')
    # Original source plates use two known widths; render them with external CSS under CSP.
    for width,cls in ((34,'diagram-normal'),(38,'diagram-wide')):
        text=text.replace('style="display:block;width:100%;max-width:'+str(width)+'rem;height:auto;margin:auto"', 'class="'+cls+'"')
    def slugify(m):
        attrs=m.group(1)
        if re.search(r'\bid\s*=',attrs,re.I):return m.group(0)
        slug=re.sub(r'[^\w-]+','-',unicodedata.normalize("NFC",plain(m.group(2))).lower()).strip('-') or 'section'
        return f'<h2{attrs} id="{slug}">{m.group(2)}</h2>'
    text=re.sub(r'<h2\b([^>]*)>(.*?)</h2>',slugify,text,flags=re.I|re.S)
    p=Parser();p.feed(text)
    if not p.title or not p.records or p.records[0]['tag']!='h1' or sum(x['tag']=='h1' for x in p.records)!=1 or p.bad:
        raise ValueError(f'Invalid {f.name}: expected one h1; dangerous attributes or repeated IDs: {p.bad}')
    if not any(x['tag']=='h2' for x in p.records):raise ValueError(f'No h2 sections: {f.name}')
    return text,p
def normalize_links(files,out):
    for name,p in files.items():
        for link in p.links:
            u=urlsplit(link)
            if u.scheme or u.netloc:continue
            if u.path.startswith('/'):raise ValueError(f'{name}: needs a relative URL: {link}')
            if not u.path and not u.fragment:continue
            other=u.path or name
            if other=='index.html' or other=='search.html':continue
            if other not in files:
                if not (out/other).is_file():raise ValueError(f'{name}: missing internal link {link}')
                continue
            if u.fragment and unquote(u.fragment) not in files[other].ids:
                raise ValueError(f'{name}: missing anchor {link}')
def run(out):
    out.mkdir(parents=True,exist_ok=True)
    (out/'assets').mkdir(exist_ok=True)
    for f in (BASE/'assets').iterdir():
        if f.is_file():shutil.copyfile(f,out/'assets'/f.name)
    fonts=REPO/'ui'/'fonts'
    for f in ('golos-text-cyrillic-wght-normal.woff2','golos-text-latin-wght-normal.woff2','golos-text-OFL.txt'):
        shutil.copyfile(fonts/f,out/'assets'/f)
    # Copy only explicitly approved local media, never student folders or arbitrary uploads.
    media_dir=out/'assets'/'media'
    media_dir.mkdir(exist_ok=True)
    for folder,files in [('screenshots',('works.png','check.png','docview.png','report.png','journal.png','attendance.png','stats.png','competencies.png','tasks.png','report-dark.png','subject-checks.png','model.png','look.png')),('media',('journal-export.gif','journal-practice.gif'))]:
        for filename in files:shutil.copyfile(REPO/'docs'/folder/filename, media_dir/filename)
    for filename in ('journal-practice.webm','journal-export.webm','journal-practice-poster.webp','journal-export-poster.webp','journal-practice-missing.webp','journal-practice-review.webp'):
        shutil.copyfile(BASE/'assets'/'media'/filename,media_dir/filename)
    for filename in ('bitter-latin-wght-normal.woff2','bitter-cyrillic-wght-normal.woff2','bitter-OFL.txt'):
        shutil.copyfile(fonts/filename,out/'assets'/filename)
    parts={}; records=[]; parsers={}
    for i,(src,slug,label,headline,desc,ico,tint) in enumerate(BOOK,1):
        content,p=read_part(src)
        parts[slug]=(content,p);parsers[slug+'.html']=p
        for r in p.records:
            records.append(dict(h=r['head'],s=label,u=slug+'.html'+('#'+r['id'] if r['tag']=='h2' else ''),t=' '.join(' '.join(r['txt']).split()),n=i))
    # Script, not a fetch, so search also works on disk. Built exclusively from this handbook.
    (out/'assets'/'search-data.js').write_text('window.BOOK_SEARCH='+json.dumps(records,ensure_ascii=False,separators=(',',':')).replace('<','\\u003c')+';\n',encoding='utf-8')
    normalize_links(parsers,out)
    def nav(current=''):
        return ''.join(f'<a href="{slug}.html"'+(' aria-current="page"' if slug==current else '')+f'><span class="num">0{i}</span><span>{E(label)}</span></a>' for i,(_,slug,label,*_) in enumerate(BOOK,1))
    def side_nav(current):
        rows = []
        for i, (_, slug, label, _, _, ico, tint) in enumerate(BOOK, 1):
            selected = ' aria-current="page"' if slug == current else ''
            rows.append(f'<a class="chapter-destination {tint}" href="{slug}.html"{selected}><span class="side-symbol">{icon(ico)}</span><span>{E(label)}</span></a>')
        return ''.join(rows)
    logo='<img class="brand-mark" src="assets/mark.svg" width="38" height="38" alt="">'
    def shell(title,description,body,current='',base_href=''):
        addons=('media','lab','demo') if current=='home' else ('chapter-media',) if current in parts else ()
        styles=''.join('<link rel="stylesheet" href="assets/'+x+'.css">' for x in addons)
        if current=='home':styles+='<link rel="stylesheet" href="assets/home.css">'
        scripts=''.join('<script defer src="assets/'+x+'.js"></script>' for x in addons)
        return tpl('shell.html',TITLE=E(title),BASE_HREF=base_href,DESCRIPTION=E(description,quote=True),BODY=body,COVERFLAG=(' data-cover' if current=='home' else ''),BODYCLASS=('scene-home product-home' if current=='home' else 'scene-doc'),READING=('<progress class="folio-read js-only" value="0" max="100" aria-hidden="true"></progress>' if current=='home' else ''),NAV=nav(current),EXTRASTYLES=styles,EXTRASCRIPTS=scripts,ICON_SEARCH=icon('search'),ICON_THEME=icon('theme'),ICON_MENU=icon('menu'),ICON_CLOSE=icon('close'),ICON_GIT=icon('git'),ICON_UP=icon('up'),ICON_BOOK=icon('book'),MARK=logo,GH=GH,VERSION=BASE_VERSION,BASELINE=BASELINE,SHORT=BASELINE[:7])
    def write(name,s):(out/name).write_text(s,encoding='utf-8')
    deck=[]
    for i,(_,slug,label,headline,desc,ico,tint) in enumerate(BOOK,1):
        section_count=sum(r['tag']=='h2' for r in parts[slug][1].records)
        deck.append(f'<a class="atlas-entry {tint}" href="{slug}.html"><span class="spine-id">0{i}</span><span class="spine-icon">{icon(ico)}</span><span class="spine-copy"><strong>{E(label)}</strong><small>{E(desc)}</small></span><span class="spine-count">{topics(section_count)}</span><span class="spine-more">{icon("arrow")}</span></a>')
    steps=[
        ('Экран','app.js','Карточка работы','Интерфейс запрашивает подробности одной сдачи по её ID. Открытие карточки не запускает модель и не меняет отметку.','architecture.html#arch-read-one-request','grid'),
        ('Оболочка','Tauri IPC','Два пути в одно ядро','В Windows команда api передаёт метод и JSON в Rust через Tauri. На стенде тот же интерфейс отправляет запрос по локальному HTTP.','architecture.html#arch-map','branch'),
        ('Диспетчер','dispatch','Маршрутизация команды','Диспетчер проверяет контекст вызова и режим программы. Для команды work он возвращает карточку указанной сдачи, а не весь журнал.','architecture.html#arch-ipc-index','terminal'),
        ('Состояние','Core','Одна сдача, несколько файлов','Объект Work связывает основной файл, вложения и авторов. Он относится к рабочей области; запись в журнале — отдельная сущность.','architecture.html#arch-data','layers'),
    ]
    nodes=[];traces=[]
    for i,(name,code,title,desc,href,ico) in enumerate(steps,1):
        nodes.append(f'<a href="#trace-{i}" class="trace-node" data-node="{i}"'+(' aria-current="step"' if i==1 else '')+f'><span class="node-num">0{i}</span><span class="node-glyph">{icon(ico)}</span><strong>{name}</strong><code>{code}</code></a>')
        traces.append(f'<div class="trace-detail" id="trace-{i}"><span class="trace-step">УЗЕЛ 0{i} / 04</span><h3>{title}</h3><p>{desc}</p><a class="inline-cta" href="{href}">Разбор в главе {icon("arrow")}</a></div>')
    body=tpl('home.html',DECK=''.join(deck),SIDE_NAV=side_nav(''),ICON_CHEV=icon('chev'),NODES=''.join(nodes),TRACES=''.join(traces),COUNT=topics(len(records)-len(BOOK)),VERSION=BASE_VERSION,MEDIA=tpl('media.html'),DEMO=tpl('demo.html'),LAB=tpl('lab.html'),ICON_ARROW=icon('arrow'),ICON_UP=icon('up'),GH=GH)
    write('index.html',shell('Проверка заданий · Руководство разработчика','Интерактивный путеводитель: первый вклад, код проверки, предметные правила журнала и выпуск приложения.',body,'home'))
    for i,(src,slug,label,headline,desc,ico,tint) in enumerate(BOOK,1):
        html_part,p=parts[slug]; toc=''.join(f'<a href="#{E(r["id"],quote=True)}">{E(r["head"])}</a>' for r in p.records if r['tag']=='h2')
        chapter_link=lambda direction,entry: f'<a class="turn" href="{entry[1]}.html"><span>{direction}</span><strong>{E(entry[2])} {icon("arrow")}</strong></a>'
        prev=chapter_link('Предыдущая глава',BOOK[i-2]) if i>1 else '<a class="turn" href="index.html"><span>В начало</span><strong>Обзор документации</strong></a>'
        nxt=chapter_link('Следующая глава',BOOK[i]) if i<len(BOOK) else '<a class="turn" href="search.html"><span>Дальше</span><strong>Все темы '+icon('arrow')+'</strong></a>'
        # Place the narrow-screen outline after the title and lead, before the first topic.
        mobile_toc = '<details class="mobile-toc"><summary>Темы этой главы <span>'+topics(sum(r['tag']=='h2' for r in p.records))+'</span></summary><nav aria-label="Содержание главы">'+toc+'</nav></details>'
        html_part = html_part.replace('<h2', mobile_toc + '<h2', 1)
        body=tpl('chapter.html',SIDE_NAV=side_nav(slug),OL='0'+str(i),LABEL=E(label),HEADLINE=E(headline),TOC=toc,PART=html_part,PREV=prev,NEXT=nxt,ICON_CHEV=icon('chev'),ICON_BOOK=icon('book'),TINT=tint,SECTION_COUNT=sum(r['tag']=='h2' for r in p.records))
        write(slug+'.html',shell(p.title+' · Проверка заданий',desc,body,slug))
    groups=[]
    for _,slug,label,*_ in BOOK:
        groups.append('<section><h2>'+E(label)+'</h2><ul>'+''.join(f'<li><a href="{E(r["u"],quote=True)}">{E(r["h"])}</a></li>' for r in records if r['u'].startswith(slug+'.html#'))+'</ul></section>')
    body='<main id="main" class="wrap search-page"><div class="overline"><span class="dot"></span> Навигация</div><h1>Указатель тем</h1><p class="lead">Все разделы по порядку. Введите название функции, файла или вопрос, чтобы отфильтровать список.</p><div class="search-panel js-only"><label for="full-q">Поиск по справочнику</label><input id="full-q" maxlength="250" class="full-input" type="search" placeholder="Например, аттестация или cargo test"><div id="full-results" aria-live="polite"></div></div><div class="topic-index">'+''.join(groups)+'</div></main>'
    write('search.html',shell('Указатель тем · Проверка заданий','Поиск по всем главам и список тем в документации.',body))
    write('404.html',shell('Страница не найдена · Проверка заданий','Запрошенной страницы нет.','<main id="main" class="wrap search-page"><p class="overline">404 / Страница не найдена</p><h1>Такой главы нет</h1><p>Возможно, адрес изменился. Откройте справочник и найдите тему по названию.</p><a class="button" href="index.html">На главную</a></main>',base_href='<base href="/Proverka-Zadaniy/">'))
    write('.nojekyll','')
    print(f'{len(BOOK)} chapters; {len(records)-len(BOOK)} indexed sections; {out}')
if __name__=='__main__':
    cli=argparse.ArgumentParser(description=__doc__);cli.add_argument('--out',type=Path,default=BASE/'site');cli.add_argument('--output',dest='out',type=Path,help=argparse.SUPPRESS)
    run(cli.parse_args().out)
