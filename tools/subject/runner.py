"""Локальный протокол проверки. Запускается только в изолированном процессе."""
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


def check_code(mode, count):
    # Не принимаем текст вывода за результат тестирования.
    sys.path.insert(0, str(BASE))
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
                return {"error": "script"}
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

    stats = Results()
    rc = pytest.main(["-q", "-s", "--tb=no", "-p", "no:cacheprovider", "--rootdir", str(BASE),
                      *tests], plugins=[stats])
    if rc not in (0, 1) or stats.broken or not stats.passed + stats.failed:
        return {"error": "collection"}
    return {"passed": stats.passed, "failed": stats.failed}


def main():
    job = json.loads((BASE / "job.json").read_text(encoding="utf-8"))
    mode = job["mode"]
    if mode == "probe":
        import pytest
        assert formulas([["x+x", "2x"]]) == {"results": ["pass"]}
        return {"ready": True}
    if mode == "math":
        return formulas(job["pairs"])
    return check_code(mode, job["count"])


if __name__ == "__main__":
    # В приложении нет консоли. Ограничиваем вывод и исключаем зависание на input().
    sys.stdin = open(os.devnull, "r")
    sys.stdout = sys.stderr = open(os.devnull, "w")
    try:
        result = main()
    except BaseException:
        result = {"error": "runner"}
    (BASE / "result.json").write_text(json.dumps(result), encoding="utf-8")
