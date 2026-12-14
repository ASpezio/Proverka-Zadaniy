"""Локальный протокол проверки. Студенческий код запускается только в AppContainer."""
import io
import json
import os
from pathlib import Path
import runpy
import sys

BASE = Path.cwd()


def formulas(pairs):
    import sympy as sp
    from sympy.parsing.latex import parse_latex

    def expression(source):
        # Не используем eval, sympify или parse_expr для недоверенного текста.
        if len(source) > 512 or "?" in source or any(c in source for c in ("=", "%", "#", ";", "\n")):
            raise ValueError()
        parsed = parse_latex(source.replace("−", "-"), strict=True)
        if not isinstance(parsed, sp.Expr) or parsed.has(sp.oo, -sp.oo, sp.zoo, sp.nan):
            raise ValueError()
        return parsed

    def compare(a, b):
        # У равенств с одинаковой левой частью сравниваем правые части.
        if "=" in a or "=" in b:
            x, a = a.split("=")
            y, b = b.split("=")
            if sp.simplify(expression(x) - expression(y)) != 0:
                return "review"
        diff = sp.simplify(expression(a) - expression(b))
        if diff == 0:
            return "pass"
        if diff.is_zero is False or diff.is_rational_function() and sp.cancel(diff) != 0:
            return "fail"
        return "review"

    results = []
    for pair in pairs:
        try:
            results.append(compare(*pair))
        except Exception:
            results.append("review")
    return {"results": results}


# Протокол с разделителем LF. В канал идут только данные, никогда не код
# тестов, сериализованные объекты Python или счётчики пройденных проверок.
MAX_LINE = 1024 * 1024


def send(stream, value):
    data = json.dumps(value, allow_nan=False, ensure_ascii=False).encode("utf-8") + b"\n"
    if len(data) > MAX_LINE:
        raise ValueError("Слишком большой ответ")
    stream.write(data)
    stream.flush()


def receive(stream):
    data = stream.readline(MAX_LINE + 1)
    if len(data) > MAX_LINE or not data.endswith(b"\n"):
        raise ValueError("Обрыв канала")
    return json.loads(data.decode("utf-8"))


def forbidden(tree):
    import ast
    modules = {"inspect", "ctypes", "_ctypes"}
    attrs = {"_getframe", "_current_frames", "modules", "f_back", "f_globals",
             "f_locals", "__globals__", "__subclasses__", "__code__"}
    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            if any(a.name.split(".")[0] in modules for a in node.names):
                return True
        if isinstance(node, ast.ImportFrom):
            module = (node.module or "").split(".")[0]
            if module in modules or (module == "sys" and any(a.name in attrs | {"*"} for a in node.names)):
                return True
        if isinstance(node, ast.Attribute) and node.attr in attrs:
            return True
        if isinstance(node, ast.Call):
            name = getattr(node.func, "id", None) or getattr(node.func, "attr", None)
            if name in {"getattr", "setattr", "delattr", "__import__", "import_module"} and any(
                isinstance(arg, ast.Constant) and isinstance(arg.value, str)
                and arg.value.split(".")[0] in modules | attrs for arg in node.args
            ):
                return True
        if (isinstance(node, ast.Subscript) and isinstance(node.slice, ast.Constant)
                and node.slice.value in attrs and isinstance(node.value, ast.Attribute)
                and node.value.attr == "__dict__"):
            return True
    return False


def worker(reader, writer):
    import ast
    import types
    try:
        tree = ast.parse((BASE / "solution.py").read_bytes(), filename="solution.py")
        if forbidden(tree):
            send(writer, {"error": "introspection"})
            return
        module = types.ModuleType("solution")
        module.__file__ = str(BASE / "solution.py")
        sys.modules["solution"] = module
        exec(compile(tree, "solution.py", "exec"), vars(module))
        functions = {k: v for k, v in vars(module).items() if not k.startswith("_") and callable(v)}
        send(writer, {"functions": list(functions)})
    except BaseException:
        send(writer, {"error": "solution"})
        return
    while True:
        try:
            request = receive(reader)
        except (ValueError, OSError):
            return
        try:
            value = functions[request["name"]](*request["args"], **request["kwargs"])
        except BaseException as exc:
            send(writer, {"exception": type(exc).__name__})
            continue
        try:
            send(writer, {"value": value})
        except (TypeError, ValueError, RecursionError):
            send(writer, {"error": "protocol"})


def check_code(mode, count, reader, writer):
    import types
    # В процессе преподавателя существует только модуль-посредник.
    hello = receive(reader)
    if hello.get("error") in ("introspection", "solution"):
        return {"error": hello["error"]}
    broken = False

    def proxy(name):
        def call(*args, **kwargs):
            nonlocal broken
            try:
                send(writer, {"name": name, "args": args, "kwargs": kwargs})
                reply = receive(reader)
                if "value" in reply:
                    return reply["value"]
                error = reply["exception"]
            except Exception:
                broken = True
                raise RuntimeError("Ошибка обмена с решением") from None
            # Имя исключения из решения нельзя использовать для динамического импорта.
            known = {t.__name__: t for t in (ValueError, TypeError, IndexError, KeyError, ZeroDivisionError, AssertionError)}
            raise known.get(error, RuntimeError)("Исключение в решении")
        return call

    solution = types.ModuleType("solution")
    for name in hello["functions"]:
        if not isinstance(name, str) or not name.isidentifier() or name.startswith("_"):
            return {"error": "protocol"}
        setattr(solution, name, proxy(name))
    sys.modules["solution"] = solution
    tests = [str(BASE / ("test_%d.py" % i)) for i in range(count)]
    if mode == "script":
        passed = failed = 0
        for path in tests:
            try:
                runpy.run_path(path, run_name="__main__")
                passed += 1
            except AssertionError:
                failed += 1
            except SystemExit as exc:
                if exc.code in (0, None):
                    passed += 1
                else:
                    failed += 1
            except Exception:
                return {"error": "protocol" if broken else "script"}
        if broken:
            return {"error": "protocol"}
        return {"passed": passed, "failed": failed}

    import pytest

    class Results:
        passed = failed = 0
        broken = False

        def pytest_runtest_logreport(self, report):
            if report.when == "call" and not report.skipped:
                if report.passed:
                    self.passed += 1
                else:
                    self.failed += 1
            elif report.failed:
                self.broken = True

    # Не ищем pytest.ini, setup.py и conftest.py выше папки проверки.
    config = BASE / "pytest.ini"
    config.write_text("[pytest]\n", encoding="utf-8")
    # AppContainer не открывает устройство NUL, куда pytest по умолчанию пишет лог.
    stats = Results()
    rc = pytest.main(["-q", "-s", "--tb=short", "-p", "no:cacheprovider", "-p", "no:faulthandler",
                      "-c", str(config), "--rootdir", str(BASE), "--confcutdir", str(BASE),
                      "--log-file", str(BASE / "pytest.log"), "--noconftest", "--import-mode=importlib", *tests], plugins=[stats])
    if broken:
        return {"error": "protocol"}
    if rc not in (0, 1) or stats.broken or not stats.passed + stats.failed:
        return {"error": "collection"}
    return {"passed": stats.passed, "failed": stats.failed}


def access_read(job):
    """Только локальные таблицы и подготовленные преподавателем SELECT.
    Не открываем приложение Access и не вызываем сохранённые QueryDef."""
    from decimal import Decimal
    import pyodbc
    db = (BASE / job["file"]).resolve()
    if db.parent != BASE.resolve() or db.suffix not in (".mdb", ".accdb"):
        raise ValueError("file")
    cs = "DRIVER={Microsoft Access Driver (*.mdb, *.accdb)};READONLY=TRUE;DBQ={" + str(db).replace("}", "}}") + "};"
    con = pyodbc.connect(cs, readonly=True, autocommit=True, timeout=4)
    try:
        con.timeout = 6
    except pyodbc.Error:
        pass  # Внешний таймаут Rust действует и для драйверов без SQL_ATTR_QUERY_TIMEOUT.

    def rows(sql, limit):
        cur = con.cursor().execute(sql)
        values = cur.fetchmany(limit)
        return [[None if x is None else "[BLOB]" if isinstance(x, (bytes, bytearray, memoryview))
                 else float(x) if isinstance(x, Decimal) else x if isinstance(x, (int, float))
                 else str(x)[:4096] for x in row] for row in values]

    try:
        # TABLE исключает VIEW и SYSTEM TABLE. Имена сверены с локальными
        # TableDefs (Connect пуст), чтобы не читать связанные источники.
        local = set(job["local"])
        tables = []
        for t in con.cursor().tables(tableType="TABLE").fetchall():
            name = str(t.table_name)
            if name not in local or name.lower().startswith(("msys", "~")):
                continue
            fields = [{"name": str(f.column_name), "type": str(f.type_name)}
                      for f in con.cursor().columns(table=name) if f.table_name == name]
            tables.append({"name": name, "fields": fields,
                           "rows": rows("SELECT TOP 100 * FROM [" + name.replace("]", "]]") + "]", 100)})
        try:
            links = rows("SELECT szReferencedObject,szReferencedColumn,szObject,szColumn,grbit FROM MSysRelationships", 4096)
        except pyodbc.Error:
            links = job["links"]
        results = []
        for sql in job["sql"]:
            try:
                results.append(rows(sql, 1001))
            except pyodbc.Error as exc:
                results.append({"error": str(exc)[:300]})
        return {"tables": tables, "links": links, "queries": job.get("queries", []),
                "results": results, "driver": "ODBC"}
    finally:
        con.close()


def main(reader, writer):
    job = json.loads((BASE / "job.json").read_text(encoding="utf-8"))
    mode = job["mode"]
    if mode == "access":
        return access_read(job)
    if mode == "probe":
        import pytest
        assert formulas([["x+x", "2x"]]) == {"results": ["pass"]}
        return {"ready": True}
    if mode == "math":
        return formulas(job["pairs"])
    if job.get("diagnostics"):
        # Только для встроенного теста Windows на вымышленных данных.
        sys.stdout = sys.stderr = streams[2]
    return check_code(mode, job["count"], reader, writer)


class Sink(io.RawIOBase):
    def write(self, text):
        return len(text)

    def writable(self):
        return True


if __name__ == "__main__":
    # Сохраняем двоичные каналы до перенаправления обычного print и input.
    streams = sys.stdin, sys.stdout, sys.stderr
    reader, writer = (getattr(s, "buffer", None) for s in streams[:2])
    sys.stdin = sys.__stdin__ = io.StringIO()
    sys.stdout = sys.stderr = sys.__stdout__ = sys.__stderr__ = io.TextIOWrapper(Sink(), encoding="utf-8")
    if sys.argv[1:] == ["--worker"]:
        # Пути профиля нужны Windows только до запуска интерпретатора.
        for key in ("APPDATA", "LOCALAPPDATA", "USERPROFILE"):
            os.environ.pop(key, None)
        worker(reader, writer)
    else:
        try:
            result = main(reader, writer)
        except BaseException as exc:
            result = {"error": "runner", "reason": type(exc).__name__}
        try:
            (BASE / "result.json").write_text(json.dumps(result), encoding="utf-8")
        except OSError as exc:
            print(exc, file=streams[2])
            sys.exit(1)
