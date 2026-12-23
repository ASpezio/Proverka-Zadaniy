#!/usr/bin/env python3
"""Install only the selected, checksum-pinned Linux x86_64 CI binaries to a chosen directory."""
import argparse
import hashlib
import io
from pathlib import Path
import platform
import tarfile
import time
import urllib.request

# SHA-256 from the release assets on each upstream project's GitHub release.
TOOLS = {
    'cargo-audit': (
        'https://github.com/RustSec/rustsec/releases/download/cargo-audit/v0.23.0/cargo-audit-x86_64-unknown-linux-gnu-v0.23.0.tgz',
        'b77993532b253fcbf550996d7716465ec3d734d4e74e7f87bfb65a19add0fb59'),
    'cargo-deny': (
        'https://github.com/EmbarkStudios/cargo-deny/releases/download/0.22.3/cargo-deny-0.22.3-x86_64-unknown-linux-musl.tar.gz',
        'f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c'),
    'cargo-llvm-cov': (
        'https://github.com/taiki-e/cargo-llvm-cov/releases/download/v0.9.4/cargo-llvm-cov-x86_64-unknown-linux-gnu.tar.gz',
        'd01fe75620737e7319bedcee93cd3a44d312ed0c0702cff6d4ea3e1a1f98b482')
}


def install(name, dest):
    url, digest = TOOLS[name]
    for attempt in range(3):
        try:
            with urllib.request.urlopen(url, timeout=30) as resp:
                data = resp.read(16 * 1024 * 1024 + 1)
            break
        except OSError:
            if attempt == 2:
                raise
            time.sleep(2**attempt)
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError(f'{name}: archive digest mismatch')
    with tarfile.open(fileobj=io.BytesIO(data), mode='r:gz') as archive:
        members = [x for x in archive.getmembers() if x.isfile() and Path(x.name).name == name]
        if len(members) != 1 or members[0].size > 64 * 1024 * 1024:
            raise ValueError(f'{name}: unexpected executable in archive')
        with archive.extractfile(members[0]) as src:
            bin_data = src.read()
    path = dest / name
    path.write_bytes(bin_data)
    path.chmod(0o755)
    print(f'{name}: digest verified, wrote {path}')


if __name__ == '__main__':
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument('destination', type=Path)
    args.add_argument('names', choices=tuple(TOOLS), nargs='+')
    opts = args.parse_args()
    if platform.system() != 'Linux' or platform.machine() != 'x86_64':
        raise SystemExit('Only for x86_64 Linux CI; locally use cargo install --locked with the documented versions.')
    opts.destination.mkdir(parents=True, exist_ok=True)
    for tool in opts.names:
        install(tool, opts.destination)
