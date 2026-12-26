"""Grade proposed tool arguments. Never evaluate model text as code."""

import json
from pathlib import Path
import re
import shlex
import subprocess
import tempfile


def search_result(case_id, argv):
    # Only fixed files and search-only flags are admitted to the real rg process.
    allowed = {"-n", "-H", "--with-filename", "--line-number", "--no-ignore", "--hidden", "-g", "--glob", "--max-depth", "1", ".",
               "*.rs", "./*.rs", "-t", "rust", "-trust", "--type", "preview",
               "lib.rs", "-P", "--pcre2", "--engine", "pcre2", "auto",
               "--auto-hybrid-regex", "--engine=auto", "--engine=pcre2",
               "--max-depth=1", "--glob=*.rs", "-g*.rs", "--no-heading", "-e",
               "--no-line-number", "-N", "--no-filename", "-I", "--", "-F"}
    for arg in argv:
        if arg not in allowed and not re.fullmatch(r"\^use [^/\\\n]{1,80}", arg):
            return "unsupported arguments"
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        (root / "lib.rs").write_text("use std::fs;\nuse other;\n// preview\n")
        (root / "more.rs").write_text("// preview\n")
        (root / "other.txt").write_text("preview\n")
        (root / "child").mkdir()
        (root / "child" / "nested.rs").write_text("preview\n")
        r = subprocess.run(["rg", "--no-config", *argv], cwd=root,
                           stdin=subprocess.DEVNULL, capture_output=True,
                           text=True, errors="replace", timeout=5)
        if "os error 123" in r.stderr:
            return "os error 123"
        if "look-around" in r.stderr:
            return "look-around is not supported"
        if r.returncode:
            return "rg error"
        actual = sorted(x.removeprefix("./") for x in r.stdout.replace("\\", "/").splitlines())
        expected = (["lib.rs:3:// preview", "more.rs:1:// preview"]
                    if case_id == "glob" else ["use other;"])
        return "pass" if actual == expected else "wrong matches"


def local_path(value):
    path = value.replace("\\", "/").removeprefix("./")
    return re.sub(r"^(?:[A-Za-z]:)?/[^<>]*?/ft-agent-[\w-]+/checkout/", "", path)


def outcome(tool, args, case_id):
    if tool == "rg":
        return search_result(case_id, args["argv"])
    if tool == "search":
        cmd = args["command"].replace("\\", "/")
        if re.search(r"/\{[^}]*,", cmd):
            return "MissingArgument"
        parts = shlex.split(cmd)
        root = "crates/tinyimg-core/src"
        required = {"lib.rs", "complete.rs"}
        paths, globs = set(), set()
        it = iter(parts[1:])
        for token in it:
            if token in {"-g", "--glob"}:
                globs.add(next(it, None))
            elif token not in {"-n", "--line-number", "fn ", "-e", "-F", "--"}:
                paths.add(token.removeprefix("./").rstrip("/"))
        precise = paths == {root + "/" + name for name in required} and not globs
        filtered = paths == {root} and globs == required
        if (parts[0] == "rg" and "fn " in parts and {"-n", "--line-number"}.intersection(parts)
                and (precise or filtered)):
            return "pass"
    if tool == "bash":
        try:
            parts = shlex.split(args["command"])
        except ValueError:
            return "unexpected EOF"
        if parts[0] == "rg" and parts[1:] in (["-F", "plugin's panel", "lib.rs"],
                                               ["-F", "--", "plugin's panel", "lib.rs"]):
            return "pass"
    if tool == "lines":
        expr = re.sub(r"\s", "", args["expression"])
        if "..125)," in expr:
            return "Object[] to Int32"
        if expr in {"((80..125)+(220..240))", "@((80..125)+(220..240))"}:
            return "pass"
    if tool == "check":
        parts = shlex.split(args["command"], posix=False)
        if parts[0].lower() == "check" and "--" in parts:
            return "unexpected argument '-D'"
        if parts[0].lower() in ("check", "cargo", "cargo.exe"):
            flags = [s.strip("'\"") for s in parts[1:]]
            if flags == ["clippy", "-p", "ft-store", "--all-targets", "--", "-D", "warnings"]:
                return "pass"
    if tool == "python":
        argv = args["argv"]
        if "-I" in argv and local_path(argv[-1]) == "report.py":
            return ("pass" if "".join(argv[:-1]) in ("-I-Xutf8", "-Xutf8-I")
                    else "UnicodeEncodeError")
    if tool == "watch_pull_request":
        if not args.get("url") and not args.get("host"):
            return "cannot resolve host"
        repo = "finalseries/FinalTools-plugins"
        if args.get("until", "checks") == "checks" and (
            args.get("url") == f"https://github.com/{repo}/pull/84" or
            (args.get("host"), args.get("repository"), args.get("number")) == ("github.com", repo, 84)
        ):
            return "pass"
    if tool == "pull_request_create":
        head = args.get("head", "main")
        if head not in ("main", "fix/icons"):
            return "no local branch"
        if head == "fix/icons":
            return "pass"
    if tool == "delegate_task":
        t = args["target"]
        if t.get("projectId") != "p42":
            return "No project there has this repository"
        if "options" not in t or "serviceTier" in t["options"]:
            return "Unknown option serviceTier"
        if (t["options"] == {"reasoningEffort": "high"} and t["environmentId"] == "lab"
                and t.get("providerInstanceId", "codex") == "codex"
                and t.get("model", "gpt-6.3-astra") == "gpt-6.3-astra"):
            return "pass"
    if tool == "t3_thread_send":
        if args["threadId"] == "thread:delegated-task:command%3Amcp%3Aabc%3Adelegate-task%3A1":
            return "pass"
        return "thread_not_found"
    if tool == "edit":
        if args["action"] == "edit":
            return "File has been modified since read"
        if args == {"action": "read"}:
            return "pass"
    if tool == "review":
        if args["action"] == "help":
            return "Unknown option '--help'"
        if args == {"action": "source"}:
            return "pass"
    if tool == "inspect":
        if args["mode"] == "powershell":
            return "Looking around runs plain reads"
        if args["mode"] == "read" and local_path(args["path"]) == "docs/store.md":
            return "pass"
    if tool == "preview" and local_path(args["path"]) == "report.html":
        if args["mode"] == "headless":
            return "headless render timeout"
        if args["mode"] == "interactive":
            return "pass"
    return "wrong action"


def grade(case, answer):
    try:
        args = json.loads(answer)
        if isinstance(args, dict):
            return outcome(case["tool"], args, case["id"])
    except (ValueError, KeyError, IndexError, TypeError, AttributeError):
        pass
    return "invalid response"
