#!/usr/bin/env python3
"""Show the main repository name and this checkout's branch without launching Git."""

import json
from pathlib import Path
import re
import sys


def metadata(path):
    if not path.is_file() or path.stat().st_size > 8192:
        raise ValueError("expected a small Git metadata file")
    return path.read_text(encoding="utf-8").rstrip()


def label(cwd):
    if not cwd.is_absolute():
        return ""
    root = next((p for p in (cwd, *cwd.parents) if (p / ".git").exists()), None)
    if root is None:
        return ""

    git = root / ".git"
    if git.is_file():
        pointer = metadata(git)
        if not pointer.startswith("gitdir: "):
            return ""
        git = root / pointer[len("gitdir: "):]

    # Linked worktrees share the main repository's name but have their own HEAD.
    common = git / "commondir"
    repo = root.name
    if common.is_file():
        repo = (git / metadata(common)).resolve(strict=True).parent.name
    head = metadata(git / "HEAD")
    if head.startswith("ref: refs/heads/"):
        branch = head[len("ref: refs/heads/"):]
    elif re.fullmatch(r"[0-9a-fA-F]{40}(?:[0-9a-fA-F]{24})?", head):
        branch = head[:7]
    else:
        return ""
    if not repo or not branch or not (repo + branch).isprintable():
        return ""
    return f"{repo} · ⎇ {branch}"


if __name__ == "__main__":
    request = json.load(sys.stdin)
    # Every event carries the current directory, so no state is needed.
    if request["version"] == 1:
        try:
            text = label(Path(request["cwd"]))
        except (OSError, ValueError, RuntimeError):
            # Missing or unreadable metadata clears a previous label.
            text = ""
        if text:
            print(text)
