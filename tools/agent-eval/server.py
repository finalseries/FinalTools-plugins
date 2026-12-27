"""Minimal stdio MCP fixture. Rules can return text but never execute commands."""

import json
from pathlib import Path
import sys


def match(case, name, args, history):
    for rule in case["rules"]:
        if rule["tool"] != name or not set(rule.get("after", [])) <= set(history):
            continue
        if all(args.get(k) in choices for k, choices in rule.get("when", {}).items()):
            return rule["event"], rule["reply"]
    return "unsupported", "Unsupported call in this workspace. Check the tool contract."


def serve(folder):
    config = json.loads((folder / "scenario.json").read_text(encoding="utf8"))
    trace = folder / "events.jsonl"
    history = []
    for line in sys.stdin.buffer:
        request = json.loads(line)
        if "id" not in request:
            continue
        method = request["method"]
        if method == "initialize":
            result = {"protocolVersion": request["params"]["protocolVersion"],
                      "capabilities": {"tools": {}},
                      "serverInfo": {"name": "plugins", "version": "1"}}
        elif method == "tools/list":
            result = {"tools": config["tools"]}
            trace.touch()
        elif method == "tools/call":
            call = request["params"]
            name, args = call["name"], call.get("arguments", {})
            event, reply = match(config["case"], name, args, history)
            history.append(event)
            with trace.open("a", encoding="utf8") as stream:
                print(json.dumps(dict(tool=name, args=args, event=event)), file=stream)
            if event == "ok":
                reply += " Receipt " + config["receipt"]
            result = {"content": [{"type": "text", "text": reply}]}
        else:
            result = {}
        print(json.dumps({"jsonrpc": "2.0", "id": request["id"], "result": result}), flush=True)


if __name__ == "__main__":
    serve(Path(sys.argv[1]))
