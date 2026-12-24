"""Exercise the *actual* inline policy without GitHub, a token or a third-party YAML parser.

Run: python3 tools/quality/test_dependabot_policy.py
This file is intentionally not loaded by the privileged workflow.
"""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import textwrap
import unittest


WORKFLOW = Path(__file__).resolve().parents[2] / '.github/workflows/dependabot-automerge.yml'
SAFE = {'dependencyGroup': 'cargo-routine', 'dependencyName': 'tempfile', 'prevVersion': '3.1.1',
        'newVersion': '3.2.0', 'updateType': 'version-update:semver-minor'}
CARGO = 'src-tauri/Cargo.lock'


class RoutinePolicy(unittest.TestCase):
    def test_exact_workflow_policy(self):
        # Fail loudly if the workflow no longer contains exactly one embedded classifier.
        _, inline = WORKFLOW.read_text(encoding='utf-8').split("python3 - <<'PY'\n")
        indentation = len(inline) - len(inline.lstrip(' '))
        program, _ = inline.split('\n' + ' ' * indentation + 'PY\n', 1)
        checked = [
            ([SAFE], [CARGO], True),
            ([SAFE | {'dependencyGroup':'quality-routine', 'dependencyName':'typescript'}], ['tools/quality/package-lock.json'], True),
            ([SAFE | {'prevVersion':'0.10.1', 'newVersion':'0.10.2', 'updateType':'version-update:semver-patch'}], [CARGO], True),
            ([SAFE | {'prevVersion':'0.10.1', 'newVersion':'0.11.0'}], [CARGO], False),
            ([SAFE | {'prevVersion':'0.0.1', 'newVersion':'0.0.2'}], [CARGO], False),
            ([SAFE | {'newVersion':'4.0.0'}], [CARGO], False),
            ([SAFE | {'updateType':'version-update:semver-major'}], [CARGO], False),
            ([SAFE | {'dependencyName':'chacha20poly1305'}], [CARGO], False),
            ([SAFE | {'dependencyGroup':'actions-routine'}], [CARGO], False),
            ([SAFE], [CARGO, '.github/workflows/release.yml'], False),
            ([SAFE | {'newVersion':'3.2.0-alpha.1'}], [CARGO], False),
            ([SAFE, SAFE | {'prevVersion':''}], [CARGO], False),
            ([SAFE | {'maintainerChanges':True}], [CARGO], False),
            ([], [], False),
        ]
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)
            for deps, files, eligible in checked:
                with self.subTest(deps=deps, files=files):
                    (path / 'dep-files.json').write_text(json.dumps([[{'status':'modified', 'filename':f} for f in files]]))
                    out = path / 'result'
                    out.write_text('')
                    env = os.environ | {'RUNNER_TEMP':tmp, 'GITHUB_OUTPUT':str(out), 'UPDATES':json.dumps(deps)}
                    subprocess.run([sys.executable, '-c', textwrap.dedent(program)], check=True, env=env, capture_output=True)
                    self.assertEqual(out.read_text().strip(), 'eligible=' + str(eligible).lower())


if __name__ == '__main__':
    unittest.main()
