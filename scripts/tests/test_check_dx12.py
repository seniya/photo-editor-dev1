"""Validate diagnostic child lifetime on Linux without executing any Windows application."""
import importlib.util
import os
from pathlib import Path
import sys
import tempfile
import unittest

spec = importlib.util.spec_from_file_location('check_dx12', Path(__file__).parents[1] / 'check-dx12.py')
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class DiagnosticTests(unittest.TestCase):
    """Keep successful/error/timeout results distinct and preserve the final stage."""

    def test_results_and_timeout_are_reported_without_losing_log(self):
        """A stuck diagnostic is killed; success and failure retain their real exit codes."""
        with tempfile.TemporaryDirectory() as temporary:
            for code in [0, 7]:
                log = Path(temporary) / str(code)
                result = module.run_check([sys.executable, '-c', 'raise SystemExit(' + str(code) + ')'],
                                          os.environ.copy(), log, 5)
                self.assertFalse(result['timeout'])
                self.assertEqual(code, result['exit_code'])
            log = Path(temporary) / 'timeout'
            result = module.run_check([sys.executable, '-u', '-c',
                                       'import time; print("compile started"); time.sleep(30)'],
                                      os.environ.copy(), log, 0.2)
            self.assertTrue(result['timeout'])
            self.assertIn('compile started', log.read_text())
            self.assertLess(result['seconds'], 5)


if __name__ == '__main__':
    unittest.main()
