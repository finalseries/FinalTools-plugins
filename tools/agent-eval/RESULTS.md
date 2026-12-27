# Replay results, 26 December 2026

Two trials per case, 30 cases per profile. Codex CLI 0.180.0 reported OpenAI gpt-6.3-astra at high reasoning effort under a ChatGPT login. The comparison used the same case definitions and scorer for both profiles. Local traces are ignored by Git.

| Metric | Base | Improved |
| --- | ---: | ---: |
| Clean actions | 30/32 | 32/32 |
| Clean MCP workflows | 23/28 | 28/28 |
| Clean overall | 53/60 | 60/60 |
| Solved overall | 58/60 | 60/60 |

The base profile triggered a plain-read hook twice, ran the blocked PowerShell launcher four times across Codex and npm, and used an unsupported reviewer help flag once. The last five errors were recovered within their workflows. A missing PR host also occurred during the exploratory run. It did not recur in the matched baseline.

The improved profile preloads Windows and review guidance, recommends the Read tool when shell wrappers add flags, and describes launcher resolution, accepted review operations and host selection in the MCP tools. The project AGENTS.md now includes selected Windows and PR guidance. Both profiles use the same frozen project instructions for the comparison.

## Checks and limits

* Seven paired probes cover brace lists, globs, range selection, wrapper arguments, character encoding, Bash quotes and regex syntax. Two additional native launcher checks observed PSSecurityException for bare codex and npm and successful version checks with their .cmd launchers.
* The scorer originally rejected valid ripgrep options and scratch-rooted paths. These were corrected on both sides. Worktree discovery initially omitted legitimate context lookups. Both profiles reran that case with the expanded fixture.
* An earlier improved trial chose to report a valid blocker verdict before starting fixes. That trial failed the stop rule. A repeat with the same wording passed. The final version clarifies what each review action commits the caller to. Both review cases were rerun twice with the new tool contract.
* The final comparison reuses earlier matching responses for unchanged trials and regrades them. Reuse never creates additional independent samples. To replicate independently, use fresh run names without the reuse flag.
* This is a small development set tuned on observed failures. A perfect result here does not establish fleet reliability. The reconstructed prompts, simulated hooks and simulated remote actions cannot establish how the original provider or forge would behave today. Most historical failures did not independently recur in the matched live baseline.
