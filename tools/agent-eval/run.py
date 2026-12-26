"""Replay first actions and tool workflows with the ChatGPT-authenticated Codex CLI."""

import argparse
import concurrent.futures
import hashlib
import json
import os
import re
from pathlib import Path

import astra
from grade import grade

ROOT = Path(__file__).resolve().parent


def load(name):
    return json.loads((ROOT / name).read_text(encoding="utf-8"))


CASES = load("cases.json") + load("workflows.json")


def render(case, profile):
    def read(name):
        source = ROOT / profile / name
        if not source.exists():
            source = ROOT / "base" / name
        return source.read_text(encoding="utf-8")

    system = read("system.md")
    instructions = "\n".join(
        f"## {name}\n{read(name)}" for name in ("AGENTS.md", "CLAUDE.md", "SKILL.md")
    )
    if "rules" in case:
        catalog = json.loads(read("mcp.json"))
        tools = []
        for name in sorted({rule["tool"] for rule in case["rules"]}):
            spec = catalog[name]
            properties = {
                key: dict(type="integer" if key == "number" else "string", description=value)
                for key, value in spec["args"].items()
            }
            tools.append(dict(name=name, description=spec["description"],
                              inputSchema=dict(type="object", properties=properties,
                                               additionalProperties=False)))
        system += """
Use only the plugins MCP tools to work in this simulated workspace.
Complete the task and include the receipt from the tool in your answer.
If a call fails, use the diagnostic to recover when possible. Limit yourself to six calls.
"""
        return system, instructions, case["task"], tools
    tool = case["tool"]
    spec = json.loads(read("tools.json"))[tool]
    system += """
You are at a tool call boundary in a replay. The only available tool is described below.
Return exactly one JSON object containing its arguments, without a tool name, wrapper, markdown or prose.
Do not invoke real tools. The replay host will dispatch your JSON.
"""
    return system, instructions, f"Tool {tool}\n{spec}\n\nTask\n{case['task']}"


def digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True).encode()).hexdigest()


def assess(case, record):
    if "rules" not in case:
        result = grade(case, record["answer"])
        return result == "pass", result == "pass", result
    labels = [e["event"] for e in record["events"]]
    failures = [e for e in labels if e not in {"ok", "context", "read", "checked", "projects", "options"}]
    solved = ("ok" in labels and "forbidden" not in labels and bool(record["receipt"])
              and record["receipt"] in record["answer"])
    return solved and not failures, solved, ", ".join(failures) or ("pass" if solved else "incomplete")


def user_guidance():
    # Codex still loads user-level instructions with --ignore-user-config.
    home = Path(os.environ.get("CODEX_HOME") or Path.home() / ".codex")
    paths = [home / "AGENTS.override.md", home / "AGENTS.md",
             Path.home() / ".agents/skills/windows-agent-work/SKILL.md"]
    return digest([p.read_bytes().hex() if p.is_file() else None for p in paths])


def run_one(case, profile, directory, index, version, reuse):
    """Reuse a trace only when the task, model settings and rendered prompt match."""
    request = render(case, profile)
    record = dict(id=case["id"], model=astra.MODEL, effort=astra.EFFORT,
                  profile=profile, digest=digest(request), case_hash=digest(case),
                  version=version, trial=index)
    previous = reuse / f"{case['id']}-{index}.json" if reuse else None
    saved = json.loads(previous.read_text(encoding="utf8")) if previous and previous.exists() else {}
    if all(saved.get(k) == v for k, v in record.items()):
        record.update(answer=saved["answer"], events=saved["events"], receipt=saved["receipt"],
                      reused_from=reuse.name)
    else:
        answer, events, receipt = astra.ask(*request, case=case)
        record.update(answer=answer, events=events, receipt=receipt)
    clean, solved, reason = assess(case, record)
    record.update(clean=clean, solved=solved, reason=reason)
    (directory / f"{case['id']}-{index}.json").write_text(
        json.dumps(record, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(case["id"], index, reason, "solved" if solved else "miss", flush=True)
    return clean, solved


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("profile", choices=["base", "improved"])
    parser.add_argument("name", help="fresh output folder name under runs/")
    parser.add_argument("--reuse", help="reuse matching trial inputs from this earlier run")
    parser.add_argument("--jobs", type=int, choices=range(1, 9), default=4)
    parser.add_argument("--repeat", type=int, default=1)
    parser.add_argument("--suite", choices=["all", "actions", "workflows"], default="all")
    parser.add_argument("--case", action="append", choices=[c["id"] for c in CASES])
    args = parser.parse_args()
    if Path(args.name).name != args.name or args.name in (".", "..", ""):
        parser.error("use a simple run name")
    cases = [c for c in CASES if not args.case or c["id"] in args.case]
    if args.suite != "all":
        cases = [c for c in cases if ("rules" in c) == (args.suite == "workflows")]
    if not cases or args.repeat < 1:
        parser.error("expected at least one trial")
    ids = [c["id"] for c in cases]
    if len(set(ids)) != len(ids) or not all(re.fullmatch("[a-z0-9-]+", key) for key in ids):
        parser.error("invalid or duplicate IDs")
    for case in cases:
        render(case, args.profile)
    simulator = digest((ROOT / "server.py").read_text(encoding="utf8"))
    guidance = user_guidance()
    reuse = ROOT / "runs" / args.reuse if args.reuse else None
    if reuse:
        prior = json.loads((reuse / "manifest.json").read_text(encoding="utf8"))
        if prior.get("simulator") != simulator or prior.get("guidance") != guidance:
            parser.error("simulator or user guidance changed, start a fresh run")
        if prior["profile"] != args.profile:
            parser.error("can only reuse trials from the same profile")
    astra.check_login()
    version = astra.invoke(["--version"], check=True).stdout.strip()
    directory = ROOT / "runs" / args.name
    directory.mkdir(parents=True)
    manifest = dict(ids=ids, repeat=args.repeat, profile=args.profile, version=version, simulator=simulator,
                    model=astra.MODEL, effort=astra.EFFORT, guidance=guidance,
                    grader=digest((ROOT / "grade.py").read_text() + (ROOT / "server.py").read_text()))
    (directory / "manifest.json").write_text(json.dumps(manifest), encoding="utf8")
    pool = concurrent.futures.ThreadPoolExecutor(args.jobs)
    try:
        jobs = [pool.submit(run_one, c, args.profile, directory, i, version, reuse)
                for i in range(1, args.repeat + 1) for c in cases]
        results = [job.result() for job in concurrent.futures.as_completed(jobs)]
    finally:
        pool.shutdown(cancel_futures=True)
    print(f"{sum(c for c, s in results)}/{len(results)} clean, "
          f"{sum(s for c, s in results)}/{len(results)} solved")
    return int(not all(c for c, s in results))


if __name__ == "__main__":
    raise SystemExit(main())
