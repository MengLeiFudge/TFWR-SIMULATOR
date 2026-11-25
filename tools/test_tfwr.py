import hashlib
from pathlib import Path
import tempfile
import unittest
from types import SimpleNamespace

from tfwr import request_for


class RequestTest(unittest.TestCase):
    def test_default_scenario_and_exact_module_bytes(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            entry = root / "main.py"
            module = root / "helper.py"
            source = b"import helper\r\n"
            entry.write_bytes(source)
            module.write_bytes(b"label = 'caf\xc3\xa9'\n")
            args = SimpleNamespace(
                entry=entry, module=[], no_siblings=False, seed=1, mining_dlc=False,
                leaderboard=None, simulation=None, max_simulated_ns=None,
            )
            request = request_for(args)
            self.assertEqual(request["items"], {})
            self.assertEqual(request["unlocks"], [])
            self.assertEqual(request["sources"]["main"].encode("utf-8"), source)
            self.assertEqual(request["sources"]["helper"].encode("utf-8"), module.read_bytes())
            self.assertEqual(
                request["compiler_manifest"]["modules"]["main"]["output_sha256"],
                hashlib.sha256(source).hexdigest(),
            )
            args.no_siblings = True
            self.assertEqual(set(request_for(args)["sources"]), {"main"})
            args.module = [module]
            self.assertEqual(set(request_for(args)["sources"]), {"main", "helper"})
