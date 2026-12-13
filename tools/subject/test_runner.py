"""Проверка протокола на вымышленных примерах. Проверки ACL выполняются на Windows из Rust."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest


RUNNER = Path(__file__).with_name("runner.py").resolve()


class RunnerTests(unittest.TestCase):
    def run_pair(self, source, tests, mode="script"):
        with tempfile.TemporaryDirectory() as root:
            a = Path(root) / "student"
            b = Path(root) / "teacher"
            a.mkdir()
            b.mkdir()
            (a / "solution.py").write_text(source, encoding="utf-8")
            (b / "test_0.py").write_text(tests, encoding="utf-8")
            (b / "job.json").write_text(json.dumps({"mode": mode, "count": 1}))
            cmd = [sys.executable, "-B", "-X", "utf8", str(RUNNER)]
            env = {k: os.environ[k] for k in ("SystemRoot", "PYTHONPATH") if k in os.environ}
            env["PYTEST_DISABLE_PLUGIN_AUTOLOAD"] = "1"
            deadline = time.monotonic() + 3
            with subprocess.Popen(cmd + ["--worker"], cwd=a, stdin=subprocess.PIPE,
                                  stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=env) as worker:
                try:
                    subprocess.run(cmd, cwd=b, stdin=worker.stdout, stdout=worker.stdin,
                                   env=env, timeout=deadline - time.monotonic(), check=True)
                finally:
                    worker.kill()
            return json.loads((b / "result.json").read_text(encoding="utf-8"))

    def test_script(self):
        result = self.run_pair("""
import os
os.write(2, b"diagnostic\\n")
def describe(x, y=0):
    print("Текст решения")
    return [os.getpid(), x+y, os.path.exists("test_0.py"), os.getenv("HTTP_PROXY")]
""", """
import os
from solution import describe
pid, value, tests, proxy = describe(3, y=4)
assert pid != os.getpid() and value == 7 and not tests and proxy is None
""")
        self.assertEqual(result, {"passed": 1, "failed": 0})

    def test_pytest(self):
        result = self.run_pair("def double(x): return x*2", """
import solution
def test_true(): assert solution.double(2)==4
def test_false(): assert solution.double(3)==5
""", "pytest")
        self.assertEqual(result, {"passed": 1, "failed": 1})

    def test_ast_blocks_before_execution(self):
        for source in ["import ctypes as c", "from inspect import stack", "import sys; sys._getframe()",
                       "from sys import modules as m", "import sys as s; s.modules.clear()",
                       "getattr(sys, '_getframe')()", "import sys; sys.modules['pytest']=None"]:
            with self.subTest(source=source):
                result = self.run_pair("raise AssertionError()\n" + source, "assert False")
                self.assertEqual(result, {"error": "introspection"})

    def test_protocol(self):
        self.assertEqual(self.run_pair("def f(): return {1,2}", "from solution import f\nf()"),
                         {"error": "protocol"})

    def test_formulas(self):
        import runner
        self.assertEqual(runner.formulas([["x+x", "2x"], ["x^2", "x^2+1"], ["?", "x"]]),
                         {"results": ["pass", "fail", "review"]})


if __name__ == "__main__":
    unittest.main()
