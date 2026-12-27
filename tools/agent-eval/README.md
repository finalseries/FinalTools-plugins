# Windows agent replay

Run this from the repository root with Python 3.11+, Windows PowerShell 5.1, Git for Windows and ripgrep with PCRE2. The offline suite makes no model requests.

```powershell
python -B -m unittest discover -s tools/agent-eval -v
python -B tools/agent-eval/claude_probe.py
powershell.exe -NoProfile -NonInteractive -ExecutionPolicy RemoteSigned -File tools/agent-eval/probe.ps1
```

The last command uses a process-local policy for the checked-in probe. The probes run fixed examples in isolation. They check the failure signature and the repaired behavior. The PowerShell probe captures arguments in a stub for Cargo. The Python probe emulates a redirected GBK stream. A missing prerequisite or missing diagnostic fails the probe. Neither probe executes a model-generated command.

For the additional launcher check, run `python -B tools/agent-eval/launcher_probe.py` with npm-installed Codex and npm. It expects PowerShell script launchers to be blocked and the corresponding .cmd files to work. It leaves policy unchanged.

## Measure a change

Live trials consume ChatGPT allowance. The runner checks the CLI login, ignores user configuration, removes API key overrides, requires ChatGPT authentication and checks the provider, model and reasoning effort in the startup header. It uses the native Codex executable, tested on 0.180.0. No alternate model or API provider is configured.

```powershell
$lab = 'tools/agent-eval'
python -B "$lab/run.py" base before-change --repeat 2 --jobs 4
python -B "$lab/run.py" improved after-change --repeat 2 --jobs 4
python -B "$lab/compare.py" before-change after-change
```

Use new names for each run. To save allowance when iterating, pass `--reuse NAME` for an earlier run of the same profile. It regrades saved answers for matching case and prompt hashes, CLI version, model, effort and trial number. Omit it for independent samples. Add `--suite actions`, `--suite workflows` or repeated `--case shim --case flags` options to both runs to limit spending. Each selected case starts a fresh ephemeral session per repeat. Exit 1 from the runner means at least one trial was unclean. A CLI or transport failure aborts the run. Comparison requires both sets to be complete, with matching case hashes, CLI, model, grader fingerprint and trial counts. It regrades both sets of saved responses with the current scorer and exits 1 on any per-case regression, 2 on comparison errors. The console at collection time can differ after scorer corrections.

Codex can still load user-level instructions with `--ignore-user-config`. Use a clean user profile for a historical control. The runner fingerprints the user Codex instruction files and the shared windows-agent-work skill so comparisons and reuse across deployments can detect changes. Keep other installed skills fixed. A run after installing the guidance measures both profiles on that new common baseline.

## Edit the experiment

* `base/` freezes a copy of this project's original AGENTS.md, a reconstructed Claude instruction file, a small skill, a system prompt and two tool catalogs. `improved/` overrides files by name. Copy any missing layer there to experiment. The live repository guidance can change independently of the frozen control.
* `system.md` goes to the Codex model instructions file. The runner combines AGENTS.md, CLAUDE.md and SKILL.md as labeled sections in the scratch checkout's AGENTS.md. The skill is preloaded. This measures instruction content on Astra. It does not emulate Claude's runtime, skill discovery, or any unavailable historical system instructions.
* `cases.json` contains 16 one-call decisions. The model sees the task and the selected entry from `tools.json`. It emits JSON arguments. Historical arguments and the recorded diagnostic are reserved for offline tests. Add a grader in `grade.py` for a new operation. Only allowlisted search arguments reach real ripgrep on disposable data. Other commands are interpreted by limited checks. Review unrecognized alternatives before drawing conclusions.
* `workflows.json` holds 14 interactive cases. `mcp.json` defines tool descriptions and fields. The local stdio server exposes only the tools referenced in that case. Rules match in order on the tool, allowed argument values and optional earlier events in `after`. A null choice matches an omitted argument. An empty condition is a fallback. Add a success rule with event `ok`. The server appends a random receipt. All writes, reviews, launches, network accesses and PR actions in these workflows are simulations.
* An action passes when its arguments meet the fixture contract. A workflow is solved when the tool produced success, the model returned its receipt, and no forbidden action occurred. Clean also requires zero failed or unsupported calls. Context lookups do not count as failures. A recovered error counts against clean only. Keep `runs/` private. It contains model answers, local paths and traces.

## How the cases were chosen

The December 2026 scan covered Codex sessions including archived sessions, Claude root logs and T3 threads across two machines. The linked scan used truncated activity fields. These sources overlap. Counts below are distinct sessions or threads within one source, never summed. Deleted data and unlinked machines were outside the scan.

| Failure family | Observed in history | Coverage |
| --- | --- | --- |
| PowerShell brace paths and positional globs | 87 Codex sessions with a slash before a brace list and MissingArgument, 22 with literal extension globs and OS error 123 | brace, glob, Windows probes |
| PowerShell nested indexes and lost argument separator | Two recorded errors of each kind | ranges, clippy, Windows probes |
| Shell quotes, encoding and grep syntax | 33 Claude roots with unmatched apostrophes, 23 with Python Unicode errors and 11 with rejected grep expressions | quote, unicode, lookahead, report, Python probes |
| Editor preconditions and restricted reads | 6 Claude roots with stale reads, 3 with unread writes, 60 with the plain-read hook concentrated in two project directories | stale, write, hook |
| Long commands, unavailable fetches and blocked sleeps | 10, 6 and 63 Claude roots respectively | large, docs, job |
| PR context and worktrees | 2 T3 threads missing a host, 3 with a branch unavailable to the PR tool | watch, scratch, branch, worktree |
| Delegation and opaque IDs | 3 remote project mismatches, 2 option mismatches and 2 decoded child IDs in T3 | remote, options, remote-launch, opaque |
| Reviewer and Windows quoting | 8 T3 threads with unsupported help, 6 with jq parse diagnostics | review-help, flags, status |
| Preview retries | Repeated identical timed-out inputs in 8 T3 threads | timeout |

The shim case also reproduced directly when invoking Codex on this worker. The npm variant checks transfer. The two review gate cases distinguish a broken reviewer from a valid verdict using project policy. Normal blocker findings are expected workflow events. Repeated unsuccessful calls, command diagnostics and recovered errors are distinct from entire failed sessions. Counts are evidence for selection, not estimates of the model's failure rate.

The scenario texts, paths, IDs and responses are minimized examples. They do not contain raw conversations. Selected cases exercise the same decision or error signature without reproducing every original environment. See [the run notes](RESULTS.md) for observed model behavior.
