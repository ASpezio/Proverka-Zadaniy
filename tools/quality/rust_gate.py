#!/usr/bin/env python3
"""Rust quality gate. Debt allowances are data, not lint suppressions. Never edits source files."""
import argparse
import collections
import concurrent.futures
import json
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
MANIFEST = ROOT / 'tools/devserver/Cargo.toml'
BASE = Path(__file__).with_name('rust-debt.json')

def formatting():
    paths = sorted(p for tree in ('src-tauri/src', 'tools/devserver/src') for p in (ROOT / tree).rglob('*.rs'))
    paths.append(ROOT / 'src-tauri/build.rs')
    def check(p):
        # Checking via stdin intentionally avoids loading child modules twice.
        data = p.read_bytes().replace(b'\r\n', b'\n')
        proc = subprocess.run(['rustfmt', '--edition', '2021', '--emit', 'stdout'], input=data, capture_output=True)
        if proc.returncode:
            raise RuntimeError(f'{p}: {proc.stderr.decode(errors="replace")}')
        return p.relative_to(ROOT).as_posix(), data != proc.stdout.replace(b'\r\n', b'\n')
    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        return sorted(name for name, dirty in pool.map(check, paths) if dirty)

def lint():
    # Report existing deny-by-default Clippy diagnostics as well; compiler errors still fail.
    p = subprocess.run(['cargo', 'clippy', '--all-targets', '--locked', '--message-format=json',
                        '--manifest-path', str(MANIFEST), '--', '--cap-lints', 'warn'], cwd=MANIFEST.parent,
                       stdout=subprocess.PIPE, text=True)
    counts = collections.Counter()
    for line in p.stdout.splitlines():
        obj = json.loads(line)
        if obj.get('reason') != 'compiler-message':
            continue
        msg = obj['message']
        if msg['level'] not in ('warning', 'error'):
            continue
        code = (msg.get('code') or {}).get('code') or msg['level']
        span = next((s for s in msg['spans'] if s['is_primary']), None)
        if not span:
            print(msg.get('rendered', ''))
            counts[code + ' [unknown location]'] += 1
            continue
        path = (MANIFEST.parent / span['file_name']).resolve()
        name = path.relative_to(ROOT).as_posix() if path.is_relative_to(ROOT) else span['file_name']
        counts[f'{name} {code}'] += 1
        print(f'{name}:{span["line_start"]}: {code}: {msg["message"]}')
    p.check_returncode()
    return dict(sorted(counts.items()))

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('scope', choices=['fmt', 'clippy'])
    parser.add_argument('--report', type=Path)
    opt = parser.parse_args()
    base = json.loads(BASE.read_text())[opt.scope]
    current = formatting() if opt.scope == 'fmt' else lint()
    if opt.report:
        opt.report.write_text(json.dumps(current, ensure_ascii=False, indent=2) + '\n')
    if opt.scope == 'fmt':
        bad = sorted(set(current) - set(base))
        print(f'{len(current)} Rust files still differ from rustfmt; {len(bad)} outside the documented legacy list.')
    else:
        bad = [f'{key}: {value} (was {base.get(key, 0)})' for key, value in current.items()
               if value > base.get(key, 0)]
        print(f'{sum(current.values())} lint diagnostics; {len(bad)} per-file/rule budgets exceeded.')
    for msg in bad: print(msg, file=sys.stderr)
    return 1 if bad else 0
if __name__ == '__main__': sys.exit(main())
