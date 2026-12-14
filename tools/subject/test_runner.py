"""Проверка протокола на вымышленных примерах. Проверки ACL выполняются на Windows из Rust."""
import json
import os
import shutil
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest


RUNNER = Path(__file__).with_name("runner.py").resolve()


class RunnerTests(unittest.TestCase):
    @unittest.skipUnless(shutil.which("pwsh") or shutil.which("powershell"), "PowerShell required")
    def test_access_metadata_without_ace(self):
        # Подменяем только COM. Проверяем сериализацию одиночных таблиц, запросов и связей.
        script = RUNNER.with_name("access.ps1").read_text(encoding="utf-8")
        fake = """
        $db = [pscustomobject]@{
            TableDefs = @(
                @{Name="MSysObjects"}, @{Name="Remote";Connect="ODBC"},
                @{Name="Orders";Fields=@(@{Name="ID";Type=4})}
            )
            QueryDefs = @(@{Name="Saved";SQL="SELECT ID FROM Orders"})
            Relations = @(@{Table="Orders";ForeignTable="Lines";Attributes=0;
                Fields=@(@{Name="ID";ForeignName="OrderID"})})
        }
        $db | Add-Member -MemberType ScriptMethod -Name Close -Value {}
        """
        script = script[:script.index("$engine = New-Object")] + fake + script[script.index("$local = @()"):]
        with tempfile.TemporaryDirectory() as root:
            Path(root, "job.json").write_text(json.dumps({"phase":"meta","file":"work.mdb"}))
            result = subprocess.run([shutil.which("pwsh") or shutil.which("powershell"),
                                     "-NoProfile", "-NonInteractive", "-Command", script],
                                    cwd=root, capture_output=True, timeout=15, check=True)
            data = json.loads(result.stdout.decode("utf-8-sig"))
            self.assertEqual(data["local"], ["Orders"])
            self.assertEqual(data["queries"][0]["sql"], "SELECT ID FROM Orders")
            self.assertEqual(data["links"], [["Orders","ID","Lines","OrderID",0]])

            # Подменяем соединение OleDb объектом с DataTableReader из .NET.
            fake_con = """
            $con = [pscustomobject]@{}
            $con | Add-Member -MemberType ScriptMethod -Name Dispose -Value {}
            $con | Add-Member -MemberType ScriptMethod -Name CreateCommand -Value {
                $c = [pscustomobject]@{CommandTimeout=0;CommandText=""}
                $c | Add-Member -MemberType ScriptMethod -Name Dispose -Value {}
                $c | Add-Member -MemberType ScriptMethod -Name ExecuteReader -Value {
                    if ($this.CommandText -like "*MSysRelationships*") { throw "Denied" }
                    $table = [System.Data.DataTable]::new()
                    [void]$table.Columns.Add("ID",[int])
                    [void]$table.Columns.Add("Missing",[string])
                    [void]$table.Columns.Add("Attachment",[byte[]])
                    [void]$table.Columns.Add("Title",[string])
                    [void]$table.Rows.Add(42,[DBNull]::Value,([byte[]](3,5)),"Hello")
                    return ,$table.CreateDataReader()
                }
                return $c
            }
            """
            script = script[:script.index("$builder=")] + fake_con + script[script.index("foreach ($t in $tables)"):]
            Path(root, "job.json").write_text(json.dumps({"phase":"data", "file":"work.mdb",
                                                         "sql":["SELECT ID FROM Orders"]}))
            result = subprocess.run([shutil.which("pwsh") or shutil.which("powershell"),
                                     "-NoProfile", "-NonInteractive", "-Command", script],
                                    cwd=root, capture_output=True, timeout=15, check=True)
            data = json.loads(result.stdout.decode("utf-8-sig"))
            self.assertNotIn("error", data)
            self.assertEqual(data["driver"], "OLEDB")
            self.assertEqual(data["tables"][0]["fields"], [{"name":"ID", "type":"LONG"}])
            self.assertEqual(data["tables"][0]["rows"], [[42,None,"[BLOB]","Hello"]])
            self.assertEqual(data["results"], [[[42,None,"[BLOB]","Hello"]]])
            self.assertEqual(data["links"], [["Orders","ID","Lines","OrderID",0]])

    def test_access_reader_uses_only_local_tables(self):
        import runpy
        from types import SimpleNamespace
        from unittest.mock import patch

        calls = []

        class Db:
            def cursor(self):
                return self

            def tables(self, **kw):
                return SimpleNamespace(fetchall=lambda: [
                    SimpleNamespace(table_name=s) for s in ("MSysUsers", "linked", "Ответы")])

            def columns(self, table):
                return [SimpleNamespace(table_name=table, column_name="Код", type_name="LONG")]

            def execute(self, sql):
                calls.append(sql)
                return self

            def fetchmany(self, n):
                return [(i, None, b"photo") for i in range(n)] if n == 100 else []

            def close(self):
                pass

        def connect(cs, **kw):
            self.assertTrue(kw["readonly"])
            self.assertIn("READONLY=TRUE", cs)
            return Db()

        with patch.dict(sys.modules, {"pyodbc": SimpleNamespace(connect=connect, Error=ValueError)}):
            read = runpy.run_path(str(RUNNER))["access_read"]
            db = read({"file": "work.accdb", "local": ["Ответы", "MSysUsers"], "sql": []})
        self.assertEqual(len(db["tables"]), 1)
        self.assertEqual(len(db["tables"][0]["rows"]), 100)
        self.assertEqual(db["tables"][0]["rows"][0], [0, None, "[BLOB]"])
        self.assertEqual(calls[0], "SELECT TOP 100 * FROM [Ответы]")
        self.assertIn("MSysRelationships", calls[1])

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
import shutil
os.write(2, b"diagnostic\\n")
def describe(x, y=0):
    print("Текст решения")
    return [os.getpid(), x+y, os.path.exists("test_0.py"), os.getenv("HTTP_PROXY")]
""", """
import os
import shutil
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
