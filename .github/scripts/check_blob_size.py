#!/usr/bin/env python3

"""Fail when added or modified git blobs in a commit range exceed a size limit."""

import argparse
import pathlib
import subprocess
import sys

ZERO_SHA = "0" * 40


def load_allowlist(path: pathlib.Path | None) -> set[str]:
    if path is None or not path.exists():
        return set()
    entries: set[str] = set()
    for line in path.read_text(encoding="utf-8").splitlines():
        stripped = line.strip()
        if not stripped or stripped.startswith("#"):
            continue
        entries.add(stripped)
    return entries


def changed_paths(base: str, head: str, cwd: pathlib.Path | None = None) -> list[str]:
    result = subprocess.run(
        ["git", "diff", "--diff-filter=AM", "--name-only", "-z", base, head],
        cwd=cwd,
        check=True,
        capture_output=True,
    )
    raw = result.stdout.decode("utf-8", errors="surrogateescape")
    return [entry for entry in raw.split("\0") if entry]


def blob_size(rev: str, rel_path: str, cwd: pathlib.Path | None = None) -> int:
    result = subprocess.run(
        ["git", "cat-file", "-s", f"{rev}:{rel_path}"],
        cwd=cwd,
        check=True,
        capture_output=True,
        text=True,
    )
    return int(result.stdout.strip())


def find_oversized_blobs(
    base: str,
    head: str,
    max_bytes: int,
    allowlist: set[str],
    cwd: pathlib.Path | None = None,
) -> list[tuple[str, int]]:
    if not base or base == ZERO_SHA:
        return []

    oversized: list[tuple[str, int]] = []
    for rel_path in changed_paths(base, head, cwd=cwd):
        if rel_path in allowlist:
            continue
        size = blob_size(head, rel_path, cwd=cwd)
        if size > max_bytes:
            oversized.append((rel_path, size))
    return oversized


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--base", required=True)
    parser.add_argument("--head", required=True)
    parser.add_argument("--max-bytes", type=int, default=512_000)
    parser.add_argument("--allowlist", type=pathlib.Path, default=None)
    args = parser.parse_args()

    allowlist = load_allowlist(args.allowlist)
    oversized = find_oversized_blobs(
        base=args.base,
        head=args.head,
        max_bytes=args.max_bytes,
        allowlist=allowlist,
    )

    if oversized:
        print(
            f"Found changed blobs exceeding {args.max_bytes} bytes:",
            file=sys.stderr,
        )
        for rel_path, size in oversized:
            print(f"  {rel_path}: {size} bytes", file=sys.stderr)
        if args.allowlist is not None:
            print(
                f"Add justified exceptions to {args.allowlist}.",
                file=sys.stderr,
            )
        return 1

    print(f"All changed blobs are within {args.max_bytes} bytes.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
