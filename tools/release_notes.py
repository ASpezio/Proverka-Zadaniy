"""Проверить версию выпуска и взять его описание из CHANGELOG для GitHub Releases."""
import argparse
import json
import re
import tomllib
from pathlib import Path


def legacy_compatible_notes(notes: str) -> str:
    """Обычные текстовые пункты читаются и в старом окне обновления (до 2.6.3).

    Заголовки пунктов в CHANGELOG обычно выделены **жирным**. В GitHub
    передаём короткий человекочитаемый текст, не меняя историю в CHANGELOG.
    Не удаляем звёздочки из формул, путей или других частей строки.
    """
    lines = []
    for line in notes.splitlines():
        match = re.match(r"^(-|\*) (.*)$", line)
        if match:
            body = re.sub(r"^\*\*([^*\n]+)\*\*(?= |$)", r"\1", match[2], count=1)
            line = "• " + body
        lines.append(line)
    return "\n".join(lines) + "\n"


def release_notes(root: Path) -> str:
    app = root / "src-tauri"
    with (app / "Cargo.toml").open("rb") as src:
        package = tomllib.load(src)["package"]
    with (app / "Cargo.lock").open("rb") as src:
        locked = tomllib.load(src)["package"]
    version = package["version"]
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise ValueError(f"Неожиданный номер стабильного выпуска: {version}")
    versions = [p["version"] for p in locked if p["name"] == package["name"] and "source" not in p]
    tauri = json.loads((app / "tauri.conf.json").read_text(encoding="utf-8"))
    if versions != [version] or tauri["version"] != version:
        raise ValueError("Версии Cargo.toml, Cargo.lock и tauri.conf.json не совпадают")
    changelog = (root / "CHANGELOG.md").read_text(encoding="utf-8")
    headings = list(re.finditer(r"^## (.+)$", changelog, re.M))
    matches = [i for i, h in enumerate(headings) if h[1].strip() == version]
    if len(matches) != 1:
        raise ValueError(f"Нужен один раздел CHANGELOG с заголовком: ## {version}")
    i = matches[0]
    end = headings[i + 1].start() if i + 1 < len(headings) else len(changelog)
    notes = changelog[headings[i].end():end].strip()
    if not notes:
        raise ValueError(f"Пустое описание выпуска {version}")
    return legacy_compatible_notes(notes)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()
    notes = release_notes(Path(__file__).resolve().parents[1])
    if args.out:
        args.out.write_text(notes, encoding="utf-8")
    else:
        print(notes, end="")
