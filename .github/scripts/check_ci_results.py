#!/usr/bin/env python3

"""Fail a fan-in CI job unless every upstream dependency succeeded.

Workflows pass GitHub's `toJSON(needs)` payload via the NEEDS environment
variable. Skipped and cancelled dependencies are treated as failures so a
required status check cannot pass when an upstream job fails or is unexpectedly
skipped.
"""

import json
import os
import sys


def main() -> int:
    needs = json.loads(os.environ["NEEDS"])
    failures = sorted(
        (name, dependency["result"])
        for name, dependency in needs.items()
        if dependency["result"] != "success"
    )

    if failures:
        print("CI dependencies did not succeed:", file=sys.stderr)
        for name, result in failures:
            print(f"  {name}: {result}", file=sys.stderr)
        return 1

    print(f"All {len(needs)} CI dependencies succeeded.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
