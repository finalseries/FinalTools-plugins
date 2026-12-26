"""Subscription-only Codex CLI adapter. Model output is data, never shell input."""

import json
import os
import secrets
import sys
from pathlib import Path
import re
import shutil
import subprocess
import tempfile


MODEL = "gpt-6.3-astra"
EFFORT = "high"


def invoke(args, **kwargs):
    cli = shutil.which("codex.exe" if os.name == "nt" else "codex")
    if not cli and os.name == "nt" and (shim := shutil.which("codex.cmd")):
        package = Path(shim).parent / "node_modules/@openai/codex"
        bins = list(package.glob("node_modules/@openai/codex-win32-*/vendor/*/bin/codex.exe"))
        cli = str(bins[0]) if len(bins) == 1 else None
    if not cli:
        raise RuntimeError("Codex CLI missing")
    env = os.environ.copy()
    for key in ("OPENAI_API_KEY", "CODEX_API_KEY", "OPENAI_BASE_URL"):
        env.pop(key, None)
    return subprocess.run(
        [cli, *args], capture_output=True, encoding="utf-8", errors="replace",
        env=env, timeout=180, **kwargs,
    )


def check_login():
    status = invoke(["login", "status"])
    if status.returncode or "Logged in using ChatGPT" not in status.stdout + status.stderr:
        raise RuntimeError("A ChatGPT login is required. No API fallback.")


def ask(system, instructions, prompt, tools=None, *, case):
    with tempfile.TemporaryDirectory(prefix="ft-agent-") as tmp:
        folder = Path(tmp)
        root = folder / "checkout"
        root.mkdir()
        receipt = None
        extra = []
        if tools:
            receipt = secrets.token_hex(10)
            data = dict(case=case, tools=tools, receipt=receipt)
            (folder / "scenario.json").write_text(json.dumps(data), encoding="utf8")
            settings = {
                "mcp_servers.plugins.command": Path(sys.executable).as_posix(),
                "mcp_servers.plugins.args": ["-B", Path(__file__).with_name("server.py").as_posix(),
                                             folder.as_posix()],
                "mcp_servers.plugins.default_tools_approval_mode": "approve",
            }
            for key, value in settings.items():
                extra.extend(["-c", key + "=" + json.dumps(value)])
        (root / "AGENTS.md").write_text(instructions, encoding="utf-8")
        (root / "system.md").write_text(system, encoding="utf-8")
        result = invoke([
            "exec", "--ignore-user-config", "--ephemeral", "--skip-git-repo-check",
            "--no-read-memories", "--no-subagents", "--web-search", "disabled",
            "--sandbox", "read-only", "--disable", "shell_tool",
            "-c", "forced_login_method=chatgpt",
            "-c", "model_instructions_file=system.md",
            *extra, "--model", MODEL, "--effort", EFFORT, "-o", "answer.txt", "-",
        ], cwd=root, input=prompt)
        if result.returncode:
            raise RuntimeError(f"Codex exited {result.returncode}: {result.stderr[-500:]}")
        header = result.stderr.split("\nuser\n", 1)[0]
        for key, value in (("model", MODEL), ("reasoning effort", EFFORT), ("provider", "openai")):
            if not re.search(rf"^{key}: {re.escape(value)}$", header, re.M):
                raise RuntimeError(f"Cannot verify {key}={value} in Codex startup header")
        events = []
        if tools:
            trace = folder / "events.jsonl"
            if not trace.exists():
                raise RuntimeError("MCP catalog unavailable")
            events = [json.loads(s) for s in trace.read_text(encoding="utf8").splitlines()]
        return (root / "answer.txt").read_text(encoding="utf-8").strip(), events, receipt
