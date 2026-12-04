#!/usr/bin/env python3

"""Render a versioned CHANGELOG-en.md for GitHub Release notes.

GitHub Release bodies do not resolve repository-relative image links such as
`![](main_page.png)`. This script rewrites relative Markdown image URLs to
tag-pinned `raw.githubusercontent.com` URLs and verifies that every referenced
local image exists in the repository.
"""

import argparse
import pathlib
import posixpath
import re
import sys

# Matches Markdown image syntax: ![alt](target) or ![alt](target "title")
MARKDOWN_IMAGE_RE = re.compile(
    r'(!\[[^\]]*\]\()(?P<target><[^>]+>|[^\s)]+)(?P<suffix>(?:\s+"[^"]*")?\))'
)


def is_external_or_anchor(url: str) -> bool:
    lower = url.lower()
    return (
        lower.startswith(("http://", "https://", "data:", "//"))
        or url.startswith(("#", "/"))
    )


def rewrite_release_notes(
    markdown: str,
    *,
    repo: str,
    tag: str,
    changelog_dir: pathlib.PurePosixPath,
    repo_root: pathlib.Path,
) -> str:
    missing: list[str] = []

    def replace(match: re.Match[str]) -> str:
        prefix = match.group(1)
        raw_target = match.group("target")
        suffix = match.group("suffix")

        wrapped = raw_target.startswith("<") and raw_target.endswith(">")
        target = raw_target[1:-1] if wrapped else raw_target

        if is_external_or_anchor(target):
            return match.group(0)

        resolved_posix = posixpath.normpath(
            posixpath.join(changelog_dir.as_posix(), target)
        )
        if resolved_posix.startswith("..") or resolved_posix.startswith("/"):
            missing.append(f"{target} (escapes repository root)")
            return match.group(0)

        local_file = repo_root.joinpath(*resolved_posix.split("/"))
        if not local_file.is_file():
            missing.append(resolved_posix)
            return match.group(0)

        rewritten = f"https://raw.githubusercontent.com/{repo}/{tag}/{resolved_posix}"
        if wrapped:
            rewritten = f"<{rewritten}>"
        return f"{prefix}{rewritten}{suffix}"

    rendered = MARKDOWN_IMAGE_RE.sub(replace, markdown)
    if missing:
        joined = ", ".join(missing)
        raise FileNotFoundError(
            f"Release notes reference missing local image(s): {joined}"
        )
    return rendered


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--tag", required=True, help="Release git tag (e.g. v0.1.0)")
    parser.add_argument(
        "--repo",
        required=True,
        help="GitHub repository in owner/name format (e.g. lapiz-rs/lapiz)",
    )
    parser.add_argument("--output", required=True, type=pathlib.Path)
    parser.add_argument(
        "--repo-root",
        type=pathlib.Path,
        default=pathlib.Path("."),
    )
    args = parser.parse_args()

    version = args.tag.removeprefix("v")
    changelog_dir = pathlib.PurePosixPath("docs", "changelog", version)
    changelog_path = args.repo_root.joinpath(*changelog_dir.parts, "CHANGELOG-en.md")

    if not changelog_path.is_file():
        print(f"Changelog file not found: {changelog_path}", file=sys.stderr)
        return 1

    markdown = changelog_path.read_text(encoding="utf-8")
    try:
        rendered = rewrite_release_notes(
            markdown,
            repo=args.repo,
            tag=args.tag,
            changelog_dir=changelog_dir,
            repo_root=args.repo_root,
        )
    except FileNotFoundError as error:
        print(error, file=sys.stderr)
        return 1

    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(rendered, encoding="utf-8")
    print(f"Rendered release notes from {changelog_path} -> {args.output}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
