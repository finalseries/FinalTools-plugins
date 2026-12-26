"""Check matched trial sets and fail if any case regresses."""

from collections import Counter
import json
from pathlib import Path
import sys

from run import CASES, ROOT, assess, digest


def read_run(folder):
    def read(file):
        return json.loads((folder / file).read_text(encoding="utf8"))

    config = read("manifest.json")
    profile = config.pop("profile")
    scores = {}
    cases = {c['id']: c for c in CASES}
    for name in config["ids"]:
        clean = solved = 0
        reasons = Counter()
        prompts = set()
        for index in range(1, config["repeat"] + 1):
            record = read(f"{name}-{index}.json")
            if (record["id"] != name or record["trial"] != index or record["profile"] != profile
                    or any(record[k] != config[k] for k in ("model", "effort", "version"))):
                raise ValueError(f"Unexpected metadata for {name}")
            prompts.add(record["digest"])
            config[f"{name}-{index}"] = record["case_hash"]
            if digest(cases[name]) != record["case_hash"]:
                raise ValueError(f"Changed case {name}")
            # Grade the saved actions on both sides with the current scorer.
            first, complete, reason = assess(cases[name], record)
            clean += first
            solved += complete
            if not first:
                reasons[reason] += 1
        if len(prompts) != 1:
            raise ValueError(f"Prompt changed during {name}")
        scores[name] = clean, solved, dict(reasons)
    return config, scores


def compare(before, after):
    config, old = read_run(before)
    other, new = read_run(after)
    if config != other:
        raise ValueError("Mismatched suites, graders, trial counts, model or CLI version")
    regression = False
    for name, (clean, solved, reasons) in old.items():
        c, s, current = new[name]
        if reasons or current:
            print(f"{name}: clean {clean}->{c}, solved {solved}->{s}, {reasons} -> {current}")
        regression |= c < clean or s < solved
    for key, scores in (("before", old), ("after", new)):
        total = len(scores) * config["repeat"]
        print(key, sum(v[0] for v in scores.values()), "clean,",
              sum(v[1] for v in scores.values()), "solved out of", total)
    return int(regression)


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit("Usage: python compare.py BEFORE AFTER")
    try:
        sys.exit(compare(*(ROOT / "runs" / Path(n) for n in sys.argv[1:])))
    except (KeyError, OSError, ValueError) as error:
        print(error, file=sys.stderr)
        sys.exit(2)
