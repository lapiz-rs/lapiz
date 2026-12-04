"""Unit tests for CI helper scripts."""

import importlib.util
import json
import os
import pathlib
import subprocess
import tempfile
import unittest

SCRIPTS_DIR = pathlib.Path(__file__).resolve().parent


def load_module(name: str):
    spec = importlib.util.spec_from_file_location(name, SCRIPTS_DIR / f"{name}.py")
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


check_blob_size = load_module("check_blob_size")
check_ci_results = load_module("check_ci_results")


class CheckCiResultsTests(unittest.TestCase):
    def run_check(self, needs: dict[str, dict[str, str]], allowed_skipped: str = "") -> int:
        old_needs = os.environ.get("NEEDS")
        old_allowed = os.environ.get("ALLOWED_SKIPPED")
        try:
            os.environ["NEEDS"] = json.dumps(needs)
            os.environ["ALLOWED_SKIPPED"] = allowed_skipped
            return check_ci_results.main()
        finally:
            if old_needs is None:
                os.environ.pop("NEEDS", None)
            else:
                os.environ["NEEDS"] = old_needs
            if old_allowed is None:
                os.environ.pop("ALLOWED_SKIPPED", None)
            else:
                os.environ["ALLOWED_SKIPPED"] = old_allowed

    def test_all_success_passes(self) -> None:
        rc = self.run_check(
            {"a": {"result": "success"}, "b": {"result": "success"}},
        )
        self.assertEqual(rc, 0)

    def test_allowed_skipped_passes(self) -> None:
        rc = self.run_check(
            {"a": {"result": "success"}, "b": {"result": "skipped"}},
            allowed_skipped="b",
        )
        self.assertEqual(rc, 0)

    def test_unexpected_skipped_fails(self) -> None:
        rc = self.run_check(
            {"a": {"result": "success"}, "b": {"result": "skipped"}},
        )
        self.assertEqual(rc, 1)

    def test_failure_or_cancelled_fails(self) -> None:
        self.assertEqual(
            self.run_check({"a": {"result": "failure"}}),
            1,
        )
        self.assertEqual(
            self.run_check({"a": {"result": "cancelled"}}),
            1,
        )


class CheckBlobSizeTests(unittest.TestCase):
    def git(self, repo: pathlib.Path, *args: str) -> str:
        res = subprocess.run(
            ["git", *args],
            cwd=repo,
            check=True,
            capture_output=True,
            text=True,
        )
        return res.stdout.strip()

    def test_detects_oversized_and_respects_allowlist(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = pathlib.Path(tmp)
            self.git(repo, "init")
            self.git(repo, "config", "user.email", "ci@example.com")
            self.git(repo, "config", "user.name", "CI")

            (repo / "small.txt").write_bytes(b"hello")
            self.git(repo, "add", "small.txt")
            self.git(repo, "commit", "-m", "init")
            base = self.git(repo, "rev-parse", "HEAD")

            (repo / "big.bin").write_bytes(b"x" * 2048)
            self.git(repo, "add", "big.bin")
            self.git(repo, "commit", "-m", "add big file")
            head = self.git(repo, "rev-parse", "HEAD")

            oversized = check_blob_size.find_oversized_blobs(
                base=base,
                head=head,
                max_bytes=1024,
                allowlist=set(),
                cwd=repo,
            )
            self.assertEqual(oversized, [("big.bin", 2048)])

            allowed = check_blob_size.find_oversized_blobs(
                base=base,
                head=head,
                max_bytes=1024,
                allowlist={"big.bin"},
                cwd=repo,
            )
            self.assertEqual(allowed, [])

    def test_zero_base_sha_is_skipped(self) -> None:
        self.assertEqual(
            check_blob_size.find_oversized_blobs(
                base="0" * 40,
                head="HEAD",
                max_bytes=1,
                allowlist=set(),
            ),
            [],
        )

    def test_load_allowlist_ignores_comments_and_blanks(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            allowlist = pathlib.Path(tmp) / "allowlist.txt"
            allowlist.write_text("# comment\n\nassets/big.bin\n", encoding="utf-8")
            self.assertEqual(
                check_blob_size.load_allowlist(allowlist),
                {"assets/big.bin"},
            )


if __name__ == "__main__":
    unittest.main()
