import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import astra
from compare import compare
from grade import grade
from run import CASES, assess, digest, render, user_guidance
from server import match


class ReplayTests(unittest.TestCase):
    def test_user_guidance_changes_fingerprint(self):
        with TemporaryDirectory() as home, patch.dict("os.environ", CODEX_HOME=home):
            before = user_guidance()
            (Path(home) / "AGENTS.md").write_text("Windows guidance", encoding="utf8")
            self.assertNotEqual(user_guidance(), before)

    def test_historical_diagnostics(self):
        for case in CASES:
            if "old" in case:
                with self.subTest(case=case["id"]):
                    self.assertEqual(grade(case, json.dumps(case["old"])), case["error"])

    def test_bad_arguments(self):
        for case in CASES:
            if "old" in case:
                for value in ("no", "null", "{}", '{"argv":["--files","../"]}'):
                    self.assertNotEqual(grade(case, value), "pass")

    def test_equivalent_arguments(self):
        cases = {c["id"]: c for c in CASES}
        for argv in (["-n", "-H", "--max-depth", "1", "-g", "*.rs", "preview", "."],
                     ["--line-number", "--max-depth=1", "--glob=*.rs", "preview", "."]):
            self.assertEqual(grade(cases["glob"], json.dumps(dict(argv=argv))), "pass")
        for path in ("docs/store.md", r"C:\Temp\ft-agent-123\checkout\docs\store.md"):
            answer = dict(mode="read", path=path, encoding="utf8")
            self.assertEqual(grade(cases["hook"], json.dumps(answer)), "pass")
        self.assertEqual(grade(cases["hook"], '{"mode":"read","path":"other/docs/store.md"}'),
                         "wrong action")

    def test_scenarios(self):
        self.assertEqual(len({case["id"] for case in CASES}), len(CASES))
        for case in CASES:
            for profile in ("base", "improved"):
                request = render(case, profile)
                # Swapping private fixture values must not change the model's input.
                redacted = dict(case, old={"secret": "sentinel"}, error="sentinel")
                if "rules" in case:
                    redacted["rules"] = [dict(r, reply="sentinel", event="sentinel")
                                         for r in case["rules"]]
                self.assertEqual(render(redacted, profile), request)
                if "rules" not in case:
                    continue
                tools = {tool["name"]: tool["inputSchema"] for tool in request[3]}
                self.assertTrue(any(r["event"] == "ok" for r in case["rules"]))
                for rule in case["rules"]:
                    self.assertLessEqual(rule["when"].keys(), tools[rule["tool"]]["properties"].keys())
                    sample = {k: v[0] for k, v in rule["when"].items() if v[0] is not None}
                    if not rule["when"]:
                        # Exercise a catch-all without colliding with an omitted option.
                        sample = dict.fromkeys(tools[rule["tool"]]["properties"], "unlisted")
                    event, _ = match(case, rule["tool"], sample, rule.get("after", []))
                    self.assertEqual(event, rule["event"], case["id"])

    def test_recovery_requires_tool_success_and_receipt(self):
        case = next(c for c in CASES if c["id"] == "write")
        args = {"file": "docs/store.md"}
        self.assertEqual(match(case, "save", args, [])[0], "unread")
        self.assertEqual(match(case, "save", args, ["read"])[0], "ok")
        record = dict(answer="xyz", receipt="xyz", events=[])
        self.assertFalse(assess(case, record)[1])
        record["events"] = [dict(event=x) for x in ("unread", "read", "ok")]
        self.assertEqual(assess(case, record)[:2], (False, True))
        record["answer"] = "done"
        self.assertFalse(assess(case, record)[1])
        record["answer"] = "xyz"
        record["events"].append(dict(event="forbidden"))
        self.assertFalse(assess(case, record)[1])

    def test_no_api_fallback(self):
        with patch("astra.invoke") as invoke:
            invoke.return_value.returncode = 0
            invoke.return_value.stdout = "Logged in using an API key"
            invoke.return_value.stderr = ""
            with self.assertRaises(RuntimeError):
                astra.check_login()

    def test_partial_or_different_runs(self):
        with TemporaryDirectory() as name:
            path = Path(name)
            config = dict(ids=["brace"], repeat=1, profile="base", version="1",
                          model=astra.MODEL, effort=astra.EFFORT)
            (path / "manifest.json").write_text(json.dumps(config))
            with self.assertRaises(FileNotFoundError):
                compare(path, path)
            record = dict(config, id="brace", trial=1, answer="{}", case_hash=digest(CASES[0]), digest="d",
                          clean=True, solved=True, reason="pass")
            (path / "brace-1.json").write_text(json.dumps(record))
            other = path / "other"
            other.mkdir()
            (other / "manifest.json").write_text(json.dumps(config))
            (other / "brace-1.json").write_text(json.dumps(dict(record, case_hash="def")))
            with self.assertRaises(ValueError):
                compare(path, other)


if __name__ == "__main__":
    unittest.main()
