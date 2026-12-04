#!/usr/bin/env python3

"""Fail a fan-in CI job unless every upstream dependency succeeded.

Workflows pass GitHub's `toJSON(needs)` payload via the NEEDS environment
variable. Skipped and cancelled dependencies are treated as failures unless a
dependency is explicitly listed in ALLOWED_SKIPPED (for intentional path
filtering).
"""

import json
import os
import sys


def main() -> int:
    needs = json.loads(os.environ["NEEDS"])
    allowed_skipped = {
        name.strip()
        for name in os.environ.get("ALLOWED_SKIPPED", "").split(",")
        if name.strip()
    }

    failures: list[tuple[str, str]] = []
    for name, dependency in sorted(needs.items()):
        result = dependency["result"]
        if result == "success":
            continue
        if result == "skipped" and name in allowed_skipped:
            continue
        failures.append((name, result))

    if failures:
        print("CI dependencies did not succeed:", file=sys.stderr)
        for name, result in failures:
            print(f"  {name}: {result}", file=sys.stderr)
        return 1

    print(f"All {len(needs)} CI dependencies satisfied.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
