#!/usr/bin/env python3
"""Check all produced HTML links, fragment IDs, local assets and search targets."""
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import unquote, urlsplit
import json
import re
import sys
class Doc(HTMLParser):
    def __init__(self):
        super().__init__();self.ids=set();self.hrefs=[];self.errors=[];self.h1=0;self.lang=None
    def handle_starttag(self,tag,attrs):
        a=dict(attrs)
        if 'id' in a:
            if a['id'] in self.ids:self.errors.append('duplicate ID '+a['id'])
            self.ids.add(a['id'])
        if tag=='html':self.lang=a.get('lang')
        if tag=='h1':self.h1+=1
        if tag=='img' and 'alt' not in a:self.errors.append('image missing alternative text')
        if tag in ('a','link','script','img','source','video','track'):
            for key in ('href','src','poster'):
                if key in a:self.hrefs.append(a[key])
out=Path(sys.argv[1]) if len(sys.argv)>1 else Path(__file__).parent/'site'
out=out.resolve()
pages={}; issues=[]
for f in sorted(out.glob('*.html')):
    d=Doc();d.feed(f.read_text(encoding='utf-8'));pages[f.name]=d
    if d.lang!='ru' or d.h1!=1:issues.append(f'{f.name}: expected lang=ru and one h1 ({d.h1})')
    issues.extend(f'{f.name}: {s}' for s in d.errors)
required={'index.html','start.html','architecture.html','checking.html','journal.html','platform.html','handbook.html','search.html','404.html'}
for name in required-pages.keys():issues.append(f'Missing expected HTML page: {name}')
def check(name,url):
    parts=urlsplit(url)
    if parts.scheme in ('http','https','mailto'):return
    if parts.scheme or parts.netloc:
        issues.append(f'{name}: unsupported URL {url}');return
    file=unquote(parts.path) or name
    target=(out/file).resolve()
    if out not in target.parents or not target.is_file():
        issues.append(f'{name}: broken local URL {url}');return
    if parts.fragment and (file not in pages or unquote(parts.fragment) not in pages[file].ids):issues.append(f'{name}: broken fragment {url}')
for name,page in pages.items():
    for url in page.hrefs:check(name,url)
search=(out/'assets'/'search-data.js').read_text(encoding='utf-8')
records=json.loads(re.fullmatch(r'window.BOOK_SEARCH=(.*);\s*',search,re.S)[1])
for row in records:check('index.html',row['u'])
if not any('journal' in r['u'] for r in records):issues.append('Journal missing from search')
for err in issues:print(err,file=sys.stderr)
if issues:raise SystemExit(1)
print(f'OK: {len(pages)} HTML pages, {len(records)} navigation/search entries; internal links, anchors and local assets valid.')
