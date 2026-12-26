"""Reproduce three Claude tool errors and their repairs offline, without a model."""

import os
from pathlib import Path
import shutil
import subprocess
import sys


def run(args, data=b""):
    env = dict(os.environ, LC_ALL="C", PYTHONUTF8="1")
    env.pop("BASH_ENV", None)
    env.pop("ENV", None)
    return subprocess.run(args, input=data, capture_output=True, timeout=15, env=env)


def encoding():
    # Emulate a redirected GBK stream on any host. -I ignores PYTHONUTF8.
    # Pin the legacy baseline for interpreters that default to UTF-8 mode.
    program = r"""
import sys
if not sys.flags.utf8_mode:
    sys.stdout.reconfigure(encoding="gbk", errors="strict")
print("ok \U0001f680")
"""
    bad, good = (run([sys.executable, "-I", "-X", mode, "-c", program])
                 for mode in ("utf8=0", "utf8"))
    return (bad.returncode == 1 and b"UnicodeEncodeError" in bad.stderr
            and b"'gbk'" in bad.stderr and good.returncode == 0
            and good.stdout.splitlines() == ["ok \U0001f680".encode()])


def apostrophe():
    bash = shutil.which("bash")
    if os.name == "nt" and (git := shutil.which("git")):
        git_bash = Path(git).parent.parent / "bin" / "bash.exe"
        if git_bash.is_file():
            bash = str(git_bash)
    args = [bash or "bash", "--noprofile", "--norc", "-n"]
    bad = run(args, b"echo 'user's data'\n")
    good = run(args, b"""echo "user's data"\n""")
    return (bad.returncode == 2 and b"unexpected EOF" in bad.stderr
            and b"matching" in bad.stderr and good.returncode == 0
            and not good.stdout)


def lookahead():
    rows = b"active host=agent\ninactive host=test\nactive host=bot\nactive host=worker\n"
    args = ["rg", "--no-config", "--color", "never"]
    bad = run([*args, "^active host=(?!bot$)", "-"], rows)
    matches = run([*args, "^active host=", "-"], rows)
    good = run([*args, "-v", "host=bot$", "-"], matches.stdout)
    return (bad.returncode == 2 and b"look-around" in bad.stderr
            and matches.returncode == good.returncode == 0
            and good.stdout.splitlines() == [b"active host=agent", b"active host=worker"])


def main():
    failed = False
    for check in (encoding, apostrophe, lookahead):
        try:
            ok = check()
        except (OSError, subprocess.TimeoutExpired) as exc:
            print(exc, file=sys.stderr)
            ok = False
        print(check.__name__, "reproduced and repaired" if ok else "FAILED")
        failed |= not ok
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())
