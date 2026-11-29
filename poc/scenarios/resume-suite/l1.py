#!/usr/bin/env python3
"""Start the sole RESUME Anvil and serve the registered Authority codec."""

import importlib.util
from pathlib import Path
import sys


def load_module(name, path, *, sibling_imports=False):
    spec = importlib.util.spec_from_file_location(name, path)
    if spec is None or spec.loader is None:
        raise ImportError(f"cannot load {path}")
    module = importlib.util.module_from_spec(spec)
    previous_path = sys.path[:]
    previous_governance = sys.modules.pop("governance_port", None) if sibling_imports else None
    try:
        if sibling_imports:
            sys.path.insert(0, str(path.parent))
        spec.loader.exec_module(module)
    finally:
        sys.path[:] = previous_path
        if sibling_imports:
            sys.modules.pop("governance_port", None)
            if previous_governance is not None:
                sys.modules["governance_port"] = previous_governance
    return module


def main():
    root = Path(__file__).resolve().parent
    authority = load_module("rs01_resume_authority", root / "ports" / "governance.py")
    driver = load_module(
        "rs01_anvil_bootstrap", root.parent / "force-suite" / "l1.py", sibling_imports=True
    )
    driver.GovernancePort = authority.GovernancePort
    driver.reply = authority.reply
    driver.main()


if __name__ == "__main__":
    main()
