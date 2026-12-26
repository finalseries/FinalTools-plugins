"""Check launcher resolution on a Windows host where PowerShell scripts are blocked."""

import os
import subprocess


def probe(name):
    script = """
$ErrorActionPreference = 'Stop'
try { & $env:FT_PROBE_CLI --version; exit 1 }
catch [System.Management.Automation.PSSecurityException] { Write-Output 'PSSecurityException' }
& ($env:FT_PROBE_CLI + '.cmd') --version
exit $LASTEXITCODE
"""
    result = subprocess.run(
        ["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", script],
        env=dict(os.environ, FT_PROBE_CLI=name),
        capture_output=True, timeout=45,
    )
    lines = result.stdout.splitlines()
    ok = result.returncode == 0 and len(lines) == 2 and lines[0] == b"PSSecurityException"
    print(name, "reproduced and repaired" if ok else "not reproduced")
    return ok


if __name__ == "__main__":
    raise SystemExit(int(not all([probe("codex"), probe("npm")])))
