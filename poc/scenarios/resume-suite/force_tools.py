"""Use the Force suite's archive, digest, strict JSON and checkout checks."""

from importlib.util import module_from_spec, spec_from_file_location
from pathlib import Path
import sys

FORCE = Path(__file__).resolve().parents[1] / "force-suite"
sys.path.append(str(FORCE))
spec = spec_from_file_location("force_runner", FORCE / "run.py")
runner = module_from_spec(spec)
spec.loader.exec_module(runner)
