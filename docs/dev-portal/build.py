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
BASELINE = "de2a1c0a0d8c08ab019c9f4d4e8afd931980a7db"
# The package version comes from the source being built; pinned code links are
# updated separately after checking their target paths and line numbers.
BASE_VERSION = re.search(r'^version\s*=\s*"([^"\n]+)"', (REPO/"src-tauri"/"Cargo.toml").read_text(encoding="utf-8"), re.M).group(1)
BOOK = [
    ("05-start", "start", "Первый вклад", "С первого запуска до pull request", "Поднимите стенд, выберите первое изменение и подготовьте проверяемый pull request.", "book", "blue"),
    ("10-architecture", "architecture", "Архитектура", "Из чего состоит приложение", "Проследите путь вызова от интерфейса до ядра Rust и мест, где хранятся данные.", "layers", "green"),
    ("20-checking", "checking", "Проверка работ", "От файла до оценки", "Разберите импорт, рубрику, два прохода моделей и решение преподавателя.", "branch", "violet"),
    ("30-journal", "journal", "Журнал", "Как считается результат", "Различайте оценки, долги и аттестацию. Найдите правило, отвечающее за конкретное число.", "grid", "sienna"),
    ("40-platform", "platform", "Сборка и сопровождение", "От исходников до Windows", "Поднимите среду, выберите редакцию, запустите проверки и разберитесь со сбоями.", "terminal", "blue"),
    ("50-handbook", "handbook", "Преподавателю", "От первого файла до ведомости", "Пользовательский справочник: установка, подключение модели, проверка и журнал.", "book", "blue"),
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
def responsive_tables(content):
    """Add phone reading order at build time; keep one copy of each answer and link.

    Our authored chapters use flat tables, not arbitrary imported HTML. Complex
    matrices keep their native table layout inside a keyboard-scrollable region.
    """
    def matrix(markup):
        return ('<div class="matrix-shell"><p class="matrix-tip">Проведите влево, чтобы увидеть все столбцы →</p>'
                '<div class="matrix-scroll" role="region" aria-label="Сравнительная таблица, с горизонтальной прокруткой" '
                'tabindex="0">' + markup + '</div></div>')

    def convert(match):
        table = match.group()
        if 'class="coverage-table"' in table:
            return table  # already has its own accessible, single-column reading order
        head = re.search(r'<thead\b[^>]*>(.*?)</thead>', table, re.S)
        if not head:
            # Handbook installation choices and galleries are layout, not data matrices.
            return table.replace('<table>', '<table class="handbook-gallery" role="presentation">', 1)
        headers = [plain(label) for label in re.findall(r'<th\b[^>]*>(.*?)</th>', head[1], re.S)]
        if len(headers) not in (2, 3) or re.search(r'\b(?:rowspan|colspan)\s*=', table):
            return matrix(table)

        def label_row(row):
            if not re.search(r'<td(?=[\s>])', row[1]):
                return row.group()  # the header row
            cells = list(re.finditer(r'<(t[dh])(\s[^>]*)?>(.*?)</\1>', row[1], re.S))
            if len(cells) != len(headers):
                raise ValueError('Table row does not match its headings')
            return '<tr role="row">' + ''.join(
                '<' + cell[1] + ' role="' + ('rowheader' if cell[1] == 'th' else 'cell') + '"'
                + (cell[2] or '') + '><span class="entry-label" aria-hidden="true">'
                + E(headers[i]) + '</span>' + cell[3] + '</' + cell[1] + '>'
                for i, cell in enumerate(cells)
            ) + '</tr>'

        # Explicit roles preserve table semantics when narrow screens use block/grid display.
        table = table.replace('<table>', '<table class="entry-table" role="table">', 1)
        table = re.sub(r'<(thead|tbody)>', r'<\1 role="rowgroup">', table)
        table = re.sub(r'<tr>(.*?)</tr>', label_row, table, flags=re.S)
        table = table.replace('<tr>', '<tr role="row">')
        return re.sub(r'<th(?! role=)(?=[\s>])', '<th role="columnheader"', table)

    return re.sub(r'<table\b[^>]*>.*?</table>', convert, content, flags=re.S)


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
    for f in ('golos-text-cyrillic-wght-normal.woff2','golos-text-latin-wght-normal.woff2','golos-text-OFL.txt','Lora.woff'):
        shutil.copyfile(fonts/f,out/'assets'/f)
    # Copy only explicitly approved local media, never student folders or arbitrary uploads.
    media_dir=out/'assets'/'media'
    media_dir.mkdir(exist_ok=True)
    for folder,files in [('screenshots',('works.png','check.png','docview.png','report.png','journal.png','attendance.png','stats.png','competencies.png','tasks.png','report-dark.png','report-teacher.png','subject-checks.png','model.png','look.png','settings.png','generator.png','passport.png','mcplog.png','task-photo.png','model-checkers.png','drawio-preview.png','legacy-doc.png','legacy-xls.png','legacy-ppt.png','open-rtf.png','open-ods.png','open-odp.png','export-result.png','visio-preview.png','xmind-preview.png','ai-assistant-entry.png','ai-assistant-workspace.png','ai-assistant-conversation.png','provider-wizard.png','first-run-dialog.png','journal-storage-sqlite.png','handwritten-photo-editor.png','journal-student.png','passport-intervals.png','comparison-excel.png','pptx-fidelity.png','review-compact.png','ppt-reference.png','smartart-cache.png','shape-paint.png')),('media',('journal-export.gif','journal-practice.gif'))]:
        for filename in files:shutil.copyfile(REPO/'docs'/folder/filename, media_dir/filename)
    for filename in ('style-notebook.webp', 'style-liquid.webp', 'style-glass.webp', 'style-fluent.webp', 'style-swiss.webp', 'style-soft.webp', 'style-brutal.webp', 'style-news.webp', 'style-terminal.webp', 'style-neon.webp', 'style-archive.webp', 'style-orbit.webp', 'style-draft.webp', 'styles-gallery.webp', 'settings-phone.webp', 'settings-wide.webp'):
        shutil.copyfile(REPO/'docs'/'screenshots'/filename,media_dir/filename)
    for filename in ('journal-practice.webm','journal-export.webm','journal-practice-poster.webp','journal-export-poster.webp','journal-practice-missing.webp','journal-practice-review.webp','task-creation.gif','task-creation.webm','task-creation-poster.webp','work-intake.gif','work-intake.webm','work-intake-poster.webp','model-diagnostics.gif','model-diagnostics.webm','model-diagnostics-poster.webp','two-pass-setup.gif','two-pass-setup.webm','two-pass-setup-poster.webp','task-editor-live.gif','task-editor-live.webm','task-editor-live-poster.webp','journal-entry-live.gif','journal-entry-live.webm','journal-entry-live-poster.webp'):
        shutil.copyfile(BASE/'assets'/'media'/filename,media_dir/filename)
    for filename in ('bitter-latin-wght-normal.woff2','bitter-cyrillic-wght-normal.woff2','bitter-OFL.txt',
                     'jetbrains-mono-latin-wght-normal.woff2','jetbrains-mono-cyrillic-wght-normal.woff2','jetbrains-mono-OFL.txt'):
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
        styles+='<link rel="stylesheet" href="assets/brand-book.css">'
        if current=='home':styles+=''.join('<link rel="stylesheet" href="assets/'+x+'.css">' for x in ('home','brand-home','living-hero','live-review','spatial'))
        scripts=''.join('<script defer src="assets/'+x+'.js"></script>' for x in addons)+('<script defer src="assets/living-hero.js"></script><script defer src="assets/live-review.js"></script><script defer src="assets/spatial.js"></script>' if current=='home' else '')+'<script defer src="assets/brand-book.js"></script>'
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
    body=tpl('home.html',SPATIAL_HERO=tpl('spatial-hero.html'),LIVING_HERO=tpl('living-hero.html'),LIVE_REVIEW=tpl('live-review.html'),DECK=''.join(deck),SIDE_NAV=side_nav(''),ICON_CHEV=icon('chev'),NODES=''.join(nodes),TRACES=''.join(traces),COUNT=topics(len(records)-len(BOOK)),VERSION=BASE_VERSION,MEDIA=tpl('media.html'),DEMO=tpl('demo.html'),LAB=tpl('lab.html'),ICON_ARROW=icon('arrow'),ICON_UP=icon('up'),GH=GH)
    write('index.html',shell('Проверка заданий · Руководство разработчика','Интерактивный путеводитель: первый вклад, код проверки, предметные правила журнала и выпуск приложения.',body,'home'))
    for i,(src,slug,label,headline,desc,ico,tint) in enumerate(BOOK,1):
        html_part,p=parts[slug]; html_part=responsive_tables(html_part); toc=''.join(f'<a href="#{E(r["id"],quote=True)}">{E(r["head"])}</a>' for r in p.records if r['tag']=='h2')
        chapter_link=lambda direction,entry: f'<a class="turn" href="{entry[1]}.html"><span>{direction}</span><strong>{E(entry[2])} {icon("arrow")}</strong></a>'
        prev=chapter_link('Предыдущая глава',BOOK[i-2]) if i>1 else '<a class="turn" href="index.html"><span>В начало</span><strong>Обзор документации</strong></a>'
        nxt=chapter_link('Следующая глава',BOOK[i]) if i<len(BOOK) else '<a class="turn" href="search.html"><span>Дальше</span><strong>Все темы '+icon('arrow')+'</strong></a>'
        # Place the narrow-screen outline after the title and lead, before the first topic.
        mobile_toc = '<details class="mobile-toc"><summary>Темы этой главы <span>'+topics(sum(r['tag']=='h2' for r in p.records))+'</span></summary><nav aria-label="Содержание главы">'+toc+'</nav></details>'
        html_part = html_part.replace('<h2', mobile_toc + '<h2', 1)
        body=tpl('chapter.html',SIDE_NAV=side_nav(slug),OL='0'+str(i),LABEL=E(label),HEADLINE=E(headline),TOC=toc,PART=html_part,PREV=prev,NEXT=nxt,ICON_CHEV=icon('chev'),ICON_BOOK=icon('book'),TINT=tint,SECTION_COUNT=sum(r['tag']=='h2' for r in p.records))
        write(slug+'.html',shell(p.title+' · Проверка заданий',desc,body,slug))
    # The index can be browsed with scripts turned off. Full-text filtering only
    # refines links already present in HTML; the guide remains the single source.
    notes = {
        'start-install':'Выберите одну из трёх редакций Windows, скачайте установщик или EXE, сохраните данные при обновлении.',
        'start-capabilities':'Карта основных функций: проверка, журнал, модели, экспорт, данные и разработка с иллюстрациями.',
        'arch-ui-modules':'Как связаны пятнадцать JavaScript-модулей и соответствующие обработчики ядра.',
        'arch-command-boundaries':'Граница запроса: режим редакции, блокировки, актуальность версии, ошибки и сохранение.',
        'checking-chat':'Написать ИИ: спросить о выбранной работе, приложить файл, настроить микрофон и проверить предложение перед изменением оценки.',
        'checking-authoring':'Как создать условие, эталон, варианты и распределить задания.',
        'checking-integrity':'Как программа обнаруживает и объясняет ловушки, совпадения и признаки ИИ.',
        'checking-subject-lab':'Предметные проверки Excel, Access, SymPy и Python: возможности и границы расчётов.',
        'checking-moodle':'Входящие выгрузки Moodle, веб-службы и обратный перенос оценок.',
        'checking-feedback':'Как из результата сформировать адресный отзыв, PDF и материалы защиты.',
        'checking-validation':'Золотой набор, паспорт модели, A/B, экзамен и повторные прогоны.',
        'checking-research':'Исследовательские выгрузки, CTT и ограничения интерпретации обезличенных данных.',
        'journal-schedule':'Как график занятий задаёт даты выдачи, сроки и одноимённые работы.',
        'journal-statistics':'Как читать среднее, успеваемость, качество, СОУ, сценарии долгов и риски.',
        'journal-outcomes':'Как связаны РПД, критерии, доказательства, компетенции и отработка.',
        'journal-moodle':'Что импортируется через ZIP, таблицы и календарь, и когда результаты уходят на сервер.',
        'platform-workplace':'Настройки оформления, звука, уведомлений и трея без изменения правил оценивания.',
        'start-route':'С чего начать преподавателю, разработчику и тому, кто впервые собирает проект.',
        'start-terms':'Задание, сдача, результат, журнал: какой объект искать, когда автор прислал несколько файлов.',
        'start-requirements':'Какие инструменты нужны для документации, стенда и оконной сборки.',
        'start-clone':'Как получить свою копию проекта и завести ветку для отдельной правки.',
        'start-lab':'Как открыть интерфейс с учебной группой, не меняя рабочий журнал.',
        'start-code':'Путь от знакомой кнопки до обработчика интерфейса и команды ядра.',
        'start-practice':'Три небольшие правки с конкретным местом в коде и способом проверить результат.',
        'start-pr':'Что добавить в коммит, какие проверки приложить и как описать изменение.',
        'start-debug':'Куда смотреть, если команда не найдена, стенд не запускается или правка не видна.',
        'arch-map':'Как версии для Windows и локального стенда вызывают одно и то же ядро Rust.',
        'arch-read-one-request':'Проследите вызов work по ID: от открытия карточки до ответа ядра.',
        'arch-data':'Где хранится файл, кому принадлежит результат модели и как он связан с журналом.',
        'arch-files':'Какие сведения остаются на диске после закрытия приложения.',
        'arch-events':'Почему запуск возвращается раньше окончания проверки и откуда берутся события прогресса.',
        'arch-editions':'Что доступно в полной версии и что остаётся в отдельных сборках проверки и журнала.',
        'arch-extension':'Как решить, куда добавить поле: в данные работы, результат проверки или журнал.',
        'arch-find':'Где искать причину, если оценка есть в карточке, но её нет в журнале.',
        'arch-modules':'Предметная карта файлов ядра: импорт, проверка, журнал, расчёты и хранение.',
        'arch-ipc-index':'Найдите команду по имени и откройте её обработчик в исходниках.',
        'checking-intake':'Как из папки получается план импорта и где исправить автора, группу или вариант.',
        'checking-formats':'Что извлекается из текста, таблицы и вложений, а что останется за пределами проверки.',
        'checking-scope':'Чем проверка по условию и ключу отличается от режима без задания.',
        'checking-providers':'Как сервер, протокол и выбранная модель определяют маршрут студенческой работы.',
        'checking-direct-agent':'Когда ядро готовит материалы само, а когда модель запрашивает их инструментами.',
        'checking-two-pass':'Чем пакет из двух последовательных проходов отличается от смены модели на каждом файле.',
        'checking-score':'Что означают баллы рубрики и почему цитату из ответа модели сверяют с исходником.',
        'checking-recovery':'Что остаётся в очереди после паузы и как продолжить с сохранённого состояния.',
        'checking-dev-tests':'Как проверить правила оценки на небольшом стенде, без настоящей группы и внешней модели.',
        'journal-route':'Как подтверждённая оценка попадает к нужному студенту, предмету и практической работе.',
        'journal-model':'За какие данные отвечает journal.json и чем он отличается от сессии проверяющей модели.',
        'journal-scope':'Почему две колонки «ПР1» могут относиться к разным предметам и семестрам.',
        'journal-grade':'Чем отсутствие записи отличается от нуля, выставленной двойки и долга.',
        'journal-average':'Один набор оценок, разные способы усреднения: разбор расчёта перед аттестацией.',
        'journal-attestation':'Какие условия проверяются вместе со средним баллом перед выставлением зачёта.',
        'journal-attendance':'Как журнал различает пустую ячейку, отметку о присутствии и отработку.',
        'journal-import':'Как просмотреть результат сопоставления до применения данных XLSX.',
        'journal-export':'Как настройки предмета и семестра влияют на предпросмотр ведомости и выгрузку.',
        'journal-operations':'Как найти метод ядра по нужному действию в журнале.',
        'journal-recovery':'Что делать с отсутствующим или нечитаемым файлом, не подменяя его пустыми данными.',
        'journal-extension':'Как добавить расчётный столбец и проверить его область действия.',
        'journal-faq':'Что проверить при совпадающих названиях практических и расхождениях в расчёте.',
        'first-run':'Какие команды запускать для ядра и как не перепутать рабочие каталоги.',
        'which-runtime':'Когда хватит теста на Rust, когда понадобится стенд, а когда Windows.',
        'windows-build':'Инструменты Windows, WebView2 и сборка приложения из исходников.',
        'editions':'Какие исполняемые файлы и функции входят в каждую редакцию.',
        'data':'Как через app_info определить используемый каталог профиля.',
        'backups':'Как устроена атомарная запись и что сохранить перед изменением формата.',
        'privacy':'Какие данные остаются локально, а какие могут быть отправлены выбранному провайдеру.',
        'test-pyramid':'Как выбрать тест по типу правки и что проверить после исправления.',
        'ci-release':'Какие задания CI собирают релиз и какие результаты проверять.',
        'speed':'Какие длительности и числа токенов используются при расчёте скорости.',
        'troubleshooting':'С чего начать диагностику старого интерфейса, ошибок запуска и неверного профиля.',
        'source-map':'Куда перейти в исходниках и что проверить перед отправкой pull request.',
    }
    # The plate points to a real example in the selected chapter; it isn't
    # presented as a running Windows session or a mockup of application UI.
    plates = {
        'all':('report-dark','Разбор оценки в ведомости','Почему программа пометила цитату?','checking.html#proof-source'),
        'start':('look','Настройки оформления программы','Упражнение: изменить подсказку','start.html#start-practice-ui'),
        'architecture':('works','Список работ студентов','Что происходит при открытии карточки?','architecture.html#arch-read-one-request'),
        'checking':('check','Очередь студенческих работ','Зачем проверять одну очередь дважды?','checking.html#checking-two-pass'),
        'journal':('journal','Журнал успеваемости группы','В какую ячейку попадёт оценка?','journal.html#journal-route'),
        'platform':('model','Настройка провайдера модели','Какие данные получит провайдер?','platform.html#privacy'),
    }
    plates_html=[]
    for key,(shot,alt,caption,href) in plates.items():
        hidden='' if key=='all' else ' hidden'
        w,h=(1460,875) if shot=='report-dark' else (1480,1040)
        plates_html.append(f'<a class="ix-plate ix-plate-{key}" data-plate="{key}" href="{href}"{hidden}><span class="ix-picture"><img src="assets/media/{shot}.png" width="{w}" height="{h}" alt="{E(alt)}" decoding="async"'+(' fetchpriority="high"' if key=='all' else ' loading="lazy"')+'></span><span class="ix-caption"><span>'+E(caption)+'</span>'+icon('arrow')+'</span></a>')
    groups=[]; choices=[]; opts=[]; total=len(records)-len(BOOK)
    for i,(_,slug,label,_,desc,ico,_) in enumerate(BOOK,1):
        subset=[r for r in records if r['u'].startswith(slug+'.html#')]
        choices.append(f'<a href="#ix-{slug}" data-filter="{slug}">{icon(ico)}<span>{E(label)}</span><small>{len(subset)}</small></a>')
        opts.append(f'<option value="{slug}">{E(label)} ({len(subset)})</option>')
        rows=[]
        for j,r in enumerate(subset,1):
            anchor=r['u'].split('#',1)[1]
            title=re.sub(r'^\d+\.\s*','',r['h'])
            note=notes.get(anchor, '')
            # New sections remain discoverable even before an editor writes a précis.
            if not note: note=(r['t'][:135].rsplit(' ',1)[0]+'…') if len(r['t'])>135 else r['t']
            rows.append(f'<li class="ix-row"><a href="{E(r["u"],quote=True)}"><span class="ix-folio" aria-hidden="true">{i}.{j:02}</span><span class="ix-text"><strong>{E(title)}</strong><span class="ix-note">{E(note)}</span></span>{icon("arrow","ix-go")}</a></li>')
        groups.append(f'<section class="ix-group" id="ix-{slug}" data-group="{slug}" aria-labelledby="ix-label-{slug}"><header><span class="ix-chapter-symbol">{icon(ico)}</span><h2 id="ix-label-{slug}">{E(label)}</h2><p>{E(desc)}</p><a class="ix-chapter-link" href="{slug}.html">Открыть главу {icon("arrow")}</a></header><ol class="ix-rows">'+''.join(rows)+'</ol></section>')
    body=(
        '<main id="main" class="ix-book"><div class="ix-banner"><div class="wrap ix-spread"><div class="ix-desk">'
        '<a class="ix-return" href="index.html#chapters">'+icon('left')+'Справочник разработчика</a>'
        '<h1>Указатель тем</h1><p class="ix-lead">Найдите нужное место по задаче, команде или имени файла.</p>'
        '<div class="ix-search js-only"><label class="sr" for="topic-q">Найти тему</label>'+icon('search')+
        '<input type="search" id="topic-q" name="q" maxlength="250" placeholder="Найти в справочнике" autocomplete="off" spellcheck="false"><button type="button" class="ix-clear" aria-label="Очистить запрос" hidden>'+icon('close')+'</button></div>'
        '<div class="ix-hints js-only"><span>Например:</span><button type="button" data-query="аттестация">аттестация</button><button type="button" data-query="intake_plan">intake_plan</button><button type="button" data-query="cargo test">cargo test</button></div>'
        '</div><div class="ix-proof">'+''.join(plates_html)+'</div></div></div>'
        '<div class="wrap ix-body"><div class="ix-toolbar"><nav class="ix-tabs" aria-label="Отбор тем по главе"><a href="#ix-list" data-filter="all" aria-current="true"><span>Все главы</span><small>'+str(total)+'</small></a>'+''.join(choices)+'</nav>'
        '<label class="ix-mobile js-only">Глава<select id="ix-select"><option value="all">Все главы ('+str(total)+')</option>'+''.join(opts)+'</select></label></div>'
        '<div class="ix-tally"><span id="ix-count" role="status">'+topics(total)+'</span><span class="ix-tally-line" aria-hidden="true"></span><button type="button" class="ix-reset" hidden>Сбросить фильтры</button></div>'
        '<div class="ix-contents" id="ix-list">'+''.join(groups)+'</div><p class="ix-empty" hidden><strong>Такой темы не нашлось.</strong> Попробуйте часть слова, имя команды или другую главу.</p></div></main>'
    )
    write('search.html',shell('Указатель тем · Проверка заданий','Поиск по всем главам и список тем в документации.',body))
    write('404.html',shell('Страница не найдена · Проверка заданий','Запрошенной страницы нет.','<main id="main" class="wrap search-page"><p class="overline">404 / Страница не найдена</p><h1>Такой главы нет</h1><p>Возможно, адрес изменился. Откройте справочник и найдите тему по названию.</p><a class="button" href="index.html">На главную</a></main>',base_href='<base href="/Proverka-Zadaniy/">'))
    write('.nojekyll','')
    print(f'{len(BOOK)} chapters; {len(records)-len(BOOK)} indexed sections; {out}')
if __name__=='__main__':
    cli=argparse.ArgumentParser(description=__doc__);cli.add_argument('--out',type=Path,default=BASE/'site');cli.add_argument('--output',dest='out',type=Path,help=argparse.SUPPRESS)
    run(cli.parse_args().out)
