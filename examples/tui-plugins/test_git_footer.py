"""Exercise the executable through the TUI plugin protocol."""

import json
from pathlib import Path
import subprocess
import tempfile
import unittest


class GitFooterTest(unittest.TestCase):
    def footer(self, cwd, event):
        result = subprocess.run(
            [Path(__file__).with_name("git-footer.py")],
            input=json.dumps({"version": 1, "event": event, "cwd": str(cwd)}),
            capture_output=True,
            encoding="utf-8",
            check=True,
        )
        return result.stdout

    def test_linked_checkout_uses_its_own_head(self):
        with tempfile.TemporaryDirectory() as tmp:
            main = Path(tmp) / "project"
            git = main / ".git"
            worktree = git / "worktrees" / "other"
            worktree.mkdir(parents=True)
            (git / "HEAD").write_text("ref: refs/heads/main\n")
            self.assertEqual(self.footer(main, "session.started"), "project · ⎇ main\n")

            linked = Path(tmp) / "other"
            nested = linked / "src"
            nested.mkdir(parents=True)
            (linked / ".git").write_text(f"gitdir: {worktree}\n")
            (worktree / "commondir").write_text("../..\n")
            head = worktree / "HEAD"
            head.write_text("ref: refs/heads/topic/ui\n")
            self.assertEqual(self.footer(nested, "cwd.changed"), "project · ⎇ topic/ui\n")
            head.write_text("abcdef01" * 5 + "\n")
            self.assertEqual(self.footer(nested, "turn.completed"), "project · ⎇ abcdef0\n")

    def test_empty_outside_git_or_for_unsafe_metadata(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.assertEqual(self.footer(root, "turn.started"), "")
            git = root / ".git"
            git.mkdir()
            (git / "HEAD").write_text("ref: refs/heads/topic\nsecond line\n")
            self.assertEqual(self.footer(root, "refresh"), "")


if __name__ == "__main__":
    unittest.main()
