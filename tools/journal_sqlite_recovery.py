"""Приёмка постоянного журнала. Только одноразовые профили, без пользовательских файлов.

python tools/journal_sqlite_recovery.py --bin tools/devserver/target/release/devserver
Для всех испытаний передайте также --crash-bin (сборка devserver с --features journal-crash-test).
--case baseline запускается и на версии до появления постоянной БД.
"""
import argparse
import concurrent.futures
import contextlib
import http.client
import json
import os
from pathlib import Path
import queue
import re
import shutil
import signal
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parents[1]
GROUP, STUDENT = "УЧЕБНАЯ-QA", "Участник 07"
DB, MARK = "journal-storage.sqlite3", b"PV-JOURNAL-SQLITE:1\n"
EXTRA = {"opaque": ["QA-EXT-7de1", None, 3.25, {"keep": True}]}
PARTS = dict(settings=False, curriculum=False, session=False, journal=True,
             results=False, looks=False, files=False)


class Rejected(RuntimeError):
    """Штатный ответ приложения с ошибкой. Сетевой сбой не считается отказом."""


def must(value, message):
    if not value:
        raise AssertionError(message)


@contextlib.contextmanager
def rejected(label):
    try:
        yield
    except Rejected:
        pass
    else:
        raise AssertionError("Ожидался отказ: " + label)


class Server:
    def __init__(self, path, binary, file_limit=None):
        self.path, self.binary, self.file_limit = path, binary, file_limit
        self.proc = None
        self.headers = {}

    def __enter__(self):
        self.path.mkdir(exist_ok=True, parents=True)
        env = dict(os.environ, PROVERKA_DATA=str(self.path))
        opts = {}
        if self.file_limit is not None:
            # EFBIG from the kernel, not a pretend "disk full" response from the app.
            import resource

            def limit():
                signal.signal(signal.SIGXFSZ, signal.SIG_IGN)
                resource.setrlimit(resource.RLIMIT_FSIZE, (self.file_limit, self.file_limit))
            opts["preexec_fn"] = limit
        self.proc = subprocess.Popen([str(self.binary), "serve", "0", str(ROOT / "ui")],
                                     env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                     stderr=subprocess.PIPE, **opts)
        lines = queue.Queue()

        def drain():
            try:
                for raw in self.proc.stderr:
                    lines.put(raw.decode("utf-8", "replace"))
            finally:
                lines.put(None)

        self.log_thread = threading.Thread(target=drain, daemon=True)
        self.log_thread.start()
        deadline = time.monotonic() + 30
        try:
            while time.monotonic() < deadline:
                line = lines.get(timeout=max(deadline - time.monotonic(), .01))
                if line is None:
                    raise RuntimeError("Стенд закрылся до выдачи адреса")
                hit = re.search(r"http://127\.0\.0\.1:(\d+)", line)
                if hit:
                    self.port = int(hit.group(1))
                    break
            else:
                raise RuntimeError("Стенд не начал принимать соединения")
            self.headers = {"Origin": f"http://127.0.0.1:{self.port}", "X-Proverka-Client": "devserver"}
            self.headers["X-Proverka-Session"] = self.request("GET", "/dev-session")["token"]
            return self
        except BaseException:
            self.stop()
            raise

    def stop(self):
        if self.proc is not None:
            if self.proc.poll() is None:
                self.proc.kill()  # SIGKILL / TerminateProcess, no Drop/checkpoint.
            self.proc.wait(timeout=15)
            self.log_thread.join(timeout=3)
            self.proc.stderr.close()
            self.proc = None

    def __exit__(self, *_):
        self.stop()

    def request(self, method, url, data=None):
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=120)
        try:
            body = json.dumps(data, ensure_ascii=False).encode() if data is not None else None
            c.request(method, url, body, {**self.headers, "Content-Type": "application/json"})
            r = c.getresponse()
            result = json.loads(r.read())
            if r.status != 200 or (isinstance(result, dict) and result.get("error")):
                raise Rejected(f"{url}: {result.get('error', r.status)}")
            return result
        finally:
            c.close()

    def api(self, fn, **kw):
        return self.request("POST", "/api/" + fn, kw)

    def switch(self, target):
        return self.api("journal_storage_switch", target=target, confirmed=True)

    def backend(self):
        return self.api("journal_storage_status")["backend"]

    def group(self):
        return next(g for g in self.api("journal")["groups"] if g["name"] == GROUP)

    def grade(self, value=None, *, topic="ПР1", comment=""):
        if value is not None:
            self.api("journal_set", group=GROUP, student=STUDENT, code=topic,
                     grade=value, comment=comment)
        row = next(s for s in self.group()["students"] if s["name"] == STUDENT)
        return row["cells"][topic]["grade"]


def seed(path, exe):
    with Server(path, exe) as s:
        s.api("set_settings", settings={"onboarded": True, "sound": False, "updates": {"mode": "manual"}})
        p = dict(group=GROUP, names=[STUDENT, "Участник 08"])
        rev = s.api("operation_preview", target="journal_roster", params=p)["revision"]
        s.api("operation_apply", target="journal_roster", params=p, revision=rev)
        for i, (subject, semester, grade) in enumerate([
            ("Таблицы", "1 семестр", 4), ("Таблицы", "2 семестр", 0), ("Алгоритмы", "1 семестр", 2)
        ]):
            s.api("journal_topic", group=GROUP, code="ПР1", action="set", create_only=True,
                  topic=dict(subject=subject, semester=semester, kind="work"))
            key = next(x["code"] for x in s.group()["topics"]
                       if x["subject"] == subject and x["semester"] == semester)
            s.grade(grade, topic=key)
            if i == 0:
                must(key == "ПР1", "первая тема не соответствует исходному коду")
        s.api("journal_lesson", group=GROUP, date="2025-11-07", subject="Таблицы")
        s.api("journal_marks", group=GROUP, marks=[dict(student=STUDENT, date="2025-11-07", mark="н")])
        j = json.loads((path / "journal.json").read_bytes())
        must(len(j["entries"]) == 3 and j["attendance"][GROUP][STUDENT]["2025-11-07"] == "н",
             "некорректная подготовка профиля")
        must(len({e["code"] for e in j["entries"]}) == 3, "совпали внутренние коды одноимённых тем")
        must(sorted(e["grade"] for e in j["entries"]) == [0, 2, 4], "долг и двойка смешались")
        s.api("backup_now")
    return j


def legacy_extensions(j):
    j["future_test"] = EXTRA
    j["groups"][0]["future_test"] = EXTRA
    next(x for x in j["entries"] if x["grade"] == 2)["future_test"] = EXTRA
    j["topics"][GROUP]["ПР1"]["future_test"] = EXTRA


def dump(path, obj):
    path.write_text(json.dumps(obj, ensure_ascii=False), encoding="utf-8")


def doc(path):
    return json.loads((path / "journal.json").read_bytes())


def check_db(path):
    # mode=ro won't create a missing database.
    with contextlib.closing(sqlite3.connect((path / DB).as_uri() + "?mode=ro", uri=True)) as db:
        must(db.execute("PRAGMA journal_mode").fetchone()[0] == "wal", "рабочая БД не в WAL")
        must(db.execute("PRAGMA integrity_check").fetchall() == [("ok",)], "нарушена целостность")
        must(not db.execute("PRAGMA foreign_key_check").fetchall(), "нарушены внешние ключи")


def baseline(path, args):
    seed(path, args.bin)
    with Server(path, args.bin) as s:
        src = (path / "journal.json").read_bytes()
        result = s.api("journal_sqlite_rehearsal", confirmed=True)
        must(result["identical"] and result["rollback"] and result["backup"] and result["entries"] == 3,
             "репетиция SQLite не подтверждена")
        must((path / "journal.json").read_bytes() == src, "репетиция изменила исходник")


def workflow(path, args):
    original = seed(path, args.bin)
    legacy_extensions(original)
    dump(path / "journal.json", original)
    with Server(path, args.bin) as s:
        must(s.backend() == "json", "произошёл скрытый автопереход")
        with rejected("нет явного согласия"):
            s.api("journal_storage_switch", target="sqlite")
        initial = s.group()
        s.switch("sqlite")
        must(s.backend() == "sqlite" and (path / "journal.json").read_bytes() == MARK, "два рабочих источника")
        must(initial == s.group(), "при переходе изменилось представление журнала")
        check_db(path)
        # Repeated request may be idempotent or say already active, but cannot undo the migration.
        try:
            s.switch("sqlite")
        except Rejected:
            pass
        must(s.backend() == "sqlite" and initial == s.group(), "повторная миграция испортила журнал")
        s.grade(3)
        must(s.grade() == 3, "оценка не обновилась")
        backup = s.api("backup_now")["list"][0]["name"]
        saved = doc(path / "backups" / backup)
        must(saved["future_test"] == EXTRA, "снимок потерял неизвестное поле")
        s.grade(5)
        s.api("backup_restore", name=backup)
        must(s.backend() == "sqlite" and s.grade() == 3, "восстановление переключило базу или оценку")
        s.api("undo")
        must(s.backend() == "sqlite" and s.grade() == 5, "отмена восстановления испортила оценку")
        expected_group = s.group()
        pack = path.parent / "export.proverka"
        s.api("export_all", path=str(pack), parts=PARTS)
    with Server(path, args.bin) as s:
        must(s.backend() == "sqlite" and s.group() == expected_group, "не пережил перезапуск")
        s.switch("json")
        must(s.backend() == "json" and s.grade() == 5, "возврат взял старый JSON")
    actual = doc(path)
    # journal_set deliberately updates date/comment/file and normalizes its known fields; compare the
    # entire other document, not only counts. Arbitrary future fields outside the edited row survive.
    before, after = ([x for x in j["entries"] if x["code"] != "ПР1"] for j in (original, actual))
    must(before == after, "изменены чужие оценки, ноль, двойка или будущие поля")
    must({k: v for k, v in original.items() if k != "entries"} ==
         {k: v for k, v in actual.items() if k != "entries"}, "изменились другие разделы документа")
    with Server(path.parent / "import", args.bin) as dest:
        dest.api("import_all", path=str(pack), parts=PARTS)
        must(dest.group() == expected_group, "перенос взял старую оценку")
        must(doc(dest.path) == actual, "перенос потерял неизвестные поля")


def failures(path, args):
    legacy = seed(path, args.bin)
    with Server(path, args.bin) as s:
        s.switch("sqlite")
        s.grade(5)
        with contextlib.closing(sqlite3.connect(path / DB)) as lock:
            lock.execute("BEGIN IMMEDIATE")
            with rejected("БД занята другим писателем"):
                s.grade(2)
            lock.rollback()
    with Server(path, args.bin) as s:
        must(s.grade() == 5, "неудачная запись осталась на диске")
        check_db(path)
    for damaged in ("missing-marker", "damaged-marker", "stale-json"):
        test = path.parent / damaged
        shutil.copytree(path, test)
        marker = test / "journal.json"
        if damaged == "missing-marker":
            marker.unlink()
        elif damaged == "damaged-marker":
            marker.write_bytes(b"PV-JOURNAL-SQLITE:999\n")
        else:
            dump(marker, legacy)  # 4, while SQLite holds 5
        before = marker.read_bytes() if marker.exists() else None
        with Server(test, args.bin) as s:
            with rejected("неоднозначный источник: " + damaged):
                s.api("journal")
            for target in ("json", "sqlite"):
                with rejected("неподтверждённое расхождение: " + damaged):
                    s.switch(target)
        must((marker.read_bytes() if marker.exists() else None) == before,
             "указатель перезаписан без безопасного источника: " + damaged)
        check_db(test)
    for problem in ("missing", "corrupt", "future-version", "foreign-app"):
        test = path.parent / problem
        shutil.copytree(path, test)
        dbpath = test / DB
        if problem == "missing":
            dbpath.unlink()
        elif problem == "corrupt":
            dbpath.write_bytes(b"synthetic: invalid database")
        else:
            with contextlib.closing(sqlite3.connect(dbpath)) as db:
                db.execute("PRAGMA " + ("user_version=999" if problem == "future-version" else "application_id=314159"))
        before = dbpath.read_bytes() if dbpath.exists() else None
        with Server(test, args.bin) as s:
            for fn, payload in (("journal", {}), ("journal_set", dict(group=GROUP, student=STUDENT, code="ПР1", grade=3)),
                                ("journal_storage_switch", dict(target="json", confirmed=True))):
                with rejected(problem + "/" + fn):
                    s.api(fn, **payload)
        must((test / "journal.json").read_bytes() == MARK, "потерян маркер: " + problem)
        must((dbpath.read_bytes() if dbpath.exists() else None) == before,
             "сломанная БД изменена или подменена пустой: " + problem)


def unmigratable_source(path, args):
    seed(path, args.bin)
    source = path / "journal.json"
    for extra in ('"future_id":9007199254740993', '"future_id":1,"future_id":2',
                  '"future_ratio":0.100000000000000000001'):
        raw = ('{"entries": [],' + extra + '}').encode()
        source.write_bytes(raw)
        with Server(path, args.bin) as s:
            with rejected("невосстановимое представление не должно пройти сравнение"):
                s.switch("sqlite")
        must(source.read_bytes() == raw and not (path / DB).exists(),
             "при отказе был изменён источник или появилась вторая рабочая БД")


def protected(path, args):
    seed(path, args.bin)
    canary = "QA-Vault-9cH4-f71"
    with Server(path, args.bin) as s:
        s.grade(4, comment=canary)
        s.api("backup_now")
        s.switch("sqlite")
        with rejected("нельзя включить шифрование, оставив активную БД открытой"):
            s.api("vault_enable")
        must(s.backend() == "sqlite" and s.grade() == 4, "отказ шифрования изменил источник")
        s.switch("json")
        s.api("vault_enable")
        s.grade(4, comment=canary)
        before = (path / "journal.json").read_bytes()
        with rejected("защищённый профиль нельзя тихо расшифровать"):
            s.switch("sqlite")
        must(not (path / DB).exists() and (path / "journal.json").read_bytes() == before,
             "при отказе изменилась защита журнала")
        for f in path.rglob("*"):
            if f.is_file():
                must(canary.encode() not in f.read_bytes(), "маркер обнаружен открытым в " + f.name)
        must(s.grade() == 4, "отказ повредил защищённую оценку")


def readonly_backup(path, args):
    seed(path, args.bin)
    canary = "QA-cannot-seal-snapshot-5c7e"
    with Server(path, args.bin) as s:
        s.grade(4, comment=canary)
        name = s.switch("sqlite")["backup"]
        snap = path / "backups" / name / "journal.json"
        s.switch("json")
        before = snap.read_bytes()
        live = (path / "journal.json").read_bytes()
        must(canary.encode() in before and canary.encode() in live, "нет проверяемого исходного текста")
        mode = snap.stat().st_mode
        snap.chmod(0o444)
        try:
            with rejected("невозможно запечатать миграционную копию"):
                s.api("vault_enable")
            must(not (path / "vault.json").exists() and snap.read_bytes() == before and
                 (path / "journal.json").read_bytes() == live,
                 "шифрование включено частично или изменило данные до проверки")
        finally:
            snap.chmod(mode)
        s.api("vault_enable")
        must(canary.encode() not in snap.read_bytes(), "открытая миграционная копия после повторной попытки")
        must(s.grade() == 4, "оценка недоступна после повторного включения защиты")


def identities(path, args):
    source = seed(path, args.bin)
    other = "Участник 08"
    extra = dict(source["entries"][0], student=other, future_id="other", date=1700000000)
    # Interleave two students, three identically labelled topics, a numeric and an absent legacy timestamp.
    source["entries"] = [dict(x, future_id="me-" + str(i)) for i, x in enumerate(source["entries"])]
    source["entries"][0].pop("date")
    source["entries"].insert(1, extra)
    original_codes = {e["future_id"]: e["code"] for e in source["entries"]}
    dump(path / "journal.json", source)
    renamed = "Участник 19"
    with Server(path, args.bin) as s:
        s.switch("sqlite")
        s.grade(5)
        try:
            s.api("journal_student", action="rename", group=GROUP, student=STUDENT, to=renamed)
        except Rejected as e:
            # Unknown fields plus multiple row/key moves may be intentionally unsupported;
            # only this explicit conflict is acceptable. The independent re-open below proves
            # that nothing was silently reassigned or partially saved.
            if "однозначно" not in str(e):
                raise
            renamed = STUDENT
            print("  Безопасный отказ: неоднозначное переименование неизвестных полей", flush=True)
    with Server(path, args.bin) as s:
        s.api("journal_set", group=GROUP, student=renamed, code=original_codes["me-1"], grade=None)
        s.api("journal_set", group=GROUP, student=other, code=original_codes["me-2"], grade=3)
        s.switch("json")
    wanted = {("other", other, original_codes["other"], 4),
              ("me-0", renamed, original_codes["me-0"], 5),
              ("me-2", renamed, original_codes["me-2"], 2),
              (None, other, original_codes["me-2"], 3)}
    got = [(e.get("future_id"), e["student"], e["code"], e["grade"]) for e in doc(path)["entries"]]
    must(len(got) == len(wanted) and set(got) == wanted,
         "дубликат или перепутанные неизвестные поля у старых записей: " + repr(got))


def two_clients(path, args):
    seed(path, args.bin)
    with Server(path, args.bin) as a, Server(path, args.bin) as older:
        must(older.grade() == 4, "не загружена старая копия JSON")
        a.switch("sqlite")
        a.grade(3)
        with rejected("устаревший процесс сначала открыл JSON"):
            older.grade(2)
        with Server(path, args.bin) as b:
            must(b.grade() == 3, "второй процесс не прочитал оценку")
            a.grade(5)
            with rejected("устаревшая ревизия SQLite"):
                b.grade(2)
    with Server(path, args.bin) as restarted:
        must(restarted.backend() == "sqlite" and restarted.grade() == 5,
             "конкурирующая запись подменила актуальную")
    # Revision counter alone repeats after re-import (the ABA problem).
    with Server(path, args.bin) as owner:
        owner.switch("json")
        owner.switch("sqlite")
        with Server(path, args.bin) as stale:
            must(stale.grade() == 5, "не загружена начальная ревизия SQLite")
            owner.switch("json")
            owner.grade(3)
            owner.switch("sqlite")
            with rejected("ревизия от предыдущего экземпляра базы"):
                stale.grade(2)
    with Server(path, args.bin) as fresh:
        must(fresh.grade() == 3, "второе окно затёрло оценку после повторной миграции")


def old_reader(path, args):
    if not args.legacy_bin:
        return "SKIP: добавьте --legacy-bin от предыдущей версии"
    seed(path, args.legacy_bin)
    with Server(path, args.bin) as s:
        s.switch("sqlite")
        s.grade(5)
    with Server(path, args.legacy_bin) as old:
        with rejected("старый клиент не должен заменять маркер пустым журналом"):
            old.grade(2)
    with Server(path, args.bin) as s:
        must(s.backend() == "sqlite" and s.grade() == 5, "старый клиент затёр активную БД")
        s.switch("json")
    with Server(path, args.legacy_bin) as old:
        must(old.grade() == 5, "старый клиент не открыл результат обратного перехода")


def volume(path, args):
    # A slow benchmark: realistic ten-year fixture, timings are observations and not CI thresholds.
    path.mkdir()
    entries = [dict(group=f"Учебная-{year}-{g}", student=f"Участник {student}", code=f"ПР{t}",
                    grade=2 + (student + t) % 4, date=1600000000 + year * 30000000 + t,
                    file="вручную", comment="Синтетическое замечание")
               for year in range(10) for g in range(4) for student in range(25) for t in range(30)]
    dump(path / "journal.json", dict(entries=entries, future_test=EXTRA))
    dump(path / "session.json", dict(tasks=[], works=[]))
    g = entries[0]
    params = dict(group=g["group"], student=g["student"], code=g["code"], grade=5)
    control = path.parent / "json-control"
    shutil.copytree(path, control)
    with Server(control, args.bin) as s:
        t = time.monotonic()
        s.api("journal_set", **params)
        json_edit_ms = round((time.monotonic() - t) * 1000)
    started = time.monotonic()
    with Server(path, args.bin) as s:
        original = doc(path)
        # Compare what the application actually saved, not the pre-launch JSON policy of an older version.
        must(len(original["entries"]) == 30000 and original.get("future_test") == EXTRA,
             "старт потерял данные старой версии")
        s.switch("sqlite")
        migrated = time.monotonic()
        s.api("journal_set", **params)
        changed = time.monotonic()
        check_db(path)
        with contextlib.closing(sqlite3.connect((path / DB).as_uri() + "?mode=ro", uri=True)) as db:
            q = ("SELECT value FROM grade_entries WHERE json_extract(value,'$.group')=? AND "
                 "json_extract(value,'$.student')=? AND json_extract(value,'$.code')=?")
            params = g["group"], g["student"], g["code"]
            plan = " ".join(str(r[-1]) for r in db.execute("EXPLAIN QUERY PLAN " + q, params))
            must("grade_lookup" in plan and "SEARCH" in plan, "поиск использует полный обход вместо индекса: " + plan)
            values = [json.loads(row[0]) for row in db.execute(q, params)]
            must(len(values) == 1 and values[0]["grade"] == 5, "индекс не нашёл актуальную оценку")
        db_bytes = (path / DB).stat().st_size
        s.switch("json")
        actual = doc(path)
        expected = {(e["group"], e["student"], e["code"]): e["grade"] for e in original["entries"]}
        expected[params] = 5
        observed = {(e["group"], e["student"], e["code"]): e["grade"] for e in actual["entries"]}
        must(len(actual["entries"]) == 30000 and expected == observed and actual.get("future_test") == EXTRA,
             "большой журнал потерял оценки после возврата")
        print("  " + json.dumps(dict(grades=len(observed), database_bytes=db_bytes,
              start_plus_migration_ms=round((migrated-started)*1000), sql_edit_plus_view_ms=round((changed-migrated)*1000),
              json_edit_plus_view_ms=json_edit_ms,
              index="grade_lookup"), ensure_ascii=False), flush=True)


def granularity(path, args):
    seed(path, args.bin)
    with Server(path, args.bin) as s:
        s.switch("sqlite")
        # Instrument the disposable DB *only*; the timing benchmark uses a separate, untouched schema.
        tables = ("structure", "grade_entries", "study_groups", "roster_students", "study_topics",
                  "attendance_cells", "journal_revision")
        with contextlib.closing(sqlite3.connect(path / DB)) as db:
            db.execute("CREATE TABLE qa_write_log(tbl TEXT, op TEXT)")
            for table in tables:
                for op in ("INSERT", "UPDATE", "DELETE"):
                    db.execute(f"CREATE TRIGGER qa_{table}_{op} AFTER {op} ON {table} "
                               f"BEGIN INSERT INTO qa_write_log VALUES('{table}', '{op}'); END")
        s.grade(3)
        with contextlib.closing(sqlite3.connect((path / DB).as_uri() + "?mode=ro", uri=True)) as db:
            changes = sorted(db.execute("SELECT tbl, op FROM qa_write_log"))
        must(changes == [("grade_entries", "UPDATE"), ("journal_revision", "UPDATE")],
             "одна оценка переписала лишние строки: " + repr(changes))
        print("  SQL statements affecting rows: grade_entries UPDATE × 1, revision UPDATE × 1; остальные таблицы 0")


def database_full(path, args):
    must(args.crash_bin is not None, "нужен --crash-bin с тестовой фичей journal-crash-test")
    seed(path, args.bin)
    with Server(path, args.crash_bin) as s:
        s.switch("sqlite")
        (path / ".qa-full").touch()  # test-only: MAX_PAGE_COUNT = current count on the actual writer
        try:
            s.api("journal_topic", group=GROUP, code="Большая", create_only=True,
                  topic=dict(subject="Таблицы", kind="work", note="синтетика/" * 50000))
        except Rejected as exc:
            must("full" in str(exc).lower(), "не SQLITE_FULL: " + str(exc))
        else:
            raise AssertionError("SQLite принял запись за пределом max_page_count")
        (path / ".qa-full").unlink()
    with Server(path, args.bin) as s:
        must(s.grade() == 4 and not any(t["code"] == "Большая" for t in s.group()["topics"]),
             "после SQLITE_FULL зафиксировалась часть операции")
        check_db(path)


def bounded_file(path, args):
    if not sys.platform.startswith("linux"):
        return "SKIP: Linux RLIMIT_FSIZE, на Windows нужен отдельный том с квотой"
    seed(path, args.bin)
    with Server(path, args.bin) as s:
        s.switch("sqlite")
    # Limit only child files; never fill the host filesystem. All regular files including WAL are limited.
    with Server(path, args.bin, file_limit=131072) as s:
        must(s.grade() == 4, "невалидная подготовка лимита")
        with rejected("превышение файловой квоты"):
            s.api("journal_topic", group=GROUP, code="Лимит", create_only=True,
                  topic=dict(subject="Таблицы", kind="work", note="синтетика/" * 50000))
    with Server(path, args.bin) as s:
        must(s.grade() == 4 and s.backend() == "sqlite", "ложный успех или потеря записи при EFBIG")
        must(not any(t["code"] == "Лимит" for t in s.group()["topics"]), "частичная запись после EFBIG")
        check_db(path)


def kill_at(server, point, fn):
    armed, ready = (server.path / n for n in (".crash-armed", ".crash-ready"))
    armed.write_text(point, encoding="ascii")
    with concurrent.futures.ThreadPoolExecutor(1) as pool:
        future = pool.submit(fn)
        try:
            until = time.monotonic() + 15
            while time.monotonic() < until:
                if ready.exists() and ready.read_text(encoding="ascii").strip() == point:
                    break
                if future.done():
                    future.result()
                    raise AssertionError("Команда завершилась до контрольной точки " + point)
                time.sleep(.015)
            else:
                raise AssertionError("Не достигнута контрольная точка " + point)
        finally:
            server.stop()
            armed.unlink(missing_ok=True)
            ready.unlink(missing_ok=True)
        with contextlib.suppress(ConnectionError, http.client.RemoteDisconnected):
            future.result(timeout=3)


def crashes(path, args):
    must(args.crash_bin is not None, "нужен --crash-bin с тестовой фичей journal-crash-test")
    seed(path, args.bin)
    cases = [
        ("before_sqlite_marker", "sqlite", "json", 4), ("after_sqlite_marker", "sqlite", "sqlite", 4),
        ("before_db_commit", "edit", "sqlite", 4), ("after_db_commit", "edit", "sqlite", 5),
        ("before_json_marker", "json", "sqlite", 5), ("after_json_marker", "json", "json", 5),
    ]
    for point, op, backend, grade in cases:
        trial = path.parent / point
        shutil.copytree(path, trial)
        with Server(trial, args.crash_bin) as s:
            if op != "sqlite":
                s.switch("sqlite")
            if op == "json":
                s.grade(5)
            kill_at(s, point, (lambda: s.grade(5)) if op == "edit" else (lambda: s.switch(op)))
        with Server(trial, args.bin) as s:
            if point in ("before_sqlite_marker", "after_json_marker"):
                must(s.backend() == "recovery", "неоднозначность не показана: " + point)
                with rejected("неверифицированный источник после " + point):
                    s.api("journal")
                s.switch(backend)  # Both versions must match before this can unblock.
            must((s.backend(), s.grade()) == (backend, grade), "после kill: " + point)
            if s.backend() == "sqlite":
                check_db(trial)
            # Finish or reverse the interrupted migration and check again after a second cold restart.
            s.switch("json" if backend == "sqlite" else "sqlite")
            must(s.grade() == grade, "не удалось продолжить после " + point)
        with Server(trial, args.bin) as s:
            must(s.grade() == grade, "повторный холодный старт: " + point)
        print("  PASS kill:", point, flush=True)


CASES = dict(baseline=baseline, workflow=workflow, failures=failures, unmigratable_source=unmigratable_source, protected=protected, readonly_backup=readonly_backup,
             granularity=granularity, database_full=database_full, bounded_file=bounded_file, identities=identities, two_clients=two_clients, old_reader=old_reader, crashes=crashes, volume=volume)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--bin", required=True, type=Path, help="Собранный devserver полной редакции")
    parser.add_argument("--crash-bin", type=Path, help="devserver с --features journal-crash-test")
    parser.add_argument("--legacy-bin", type=Path, help="Стенд предыдущей версии для проверки совместимости")
    suites = parser.add_mutually_exclusive_group()
    suites.add_argument("--ci", action="store_true", help="Все быстрые проверки, без volume и старого бинарника")
    suites.add_argument("--case", action="append", choices=CASES)
    args = parser.parse_args()
    args.bin = args.bin.resolve(strict=True)
    if args.legacy_bin:
        args.legacy_bin = args.legacy_bin.resolve(strict=True)
    if args.crash_bin:
        args.crash_bin = args.crash_bin.resolve(strict=True)
    selected = [k for k in CASES if k not in ("old_reader", "volume")] if args.ci else (args.case or CASES)
    for name in selected:
        started = time.monotonic()
        with tempfile.TemporaryDirectory(prefix="pv-journal-qa-") as tmp:
            result = CASES[name](Path(tmp) / "profile", args)
        print(f"{result or 'PASS'}: {name} ({time.monotonic() - started:.2f} с)", flush=True)


if __name__ == "__main__":
    # Перенаправленный вывод Windows CI может использовать cp1252 вместо UTF-8.
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8", errors="backslashreplace")
    main()
