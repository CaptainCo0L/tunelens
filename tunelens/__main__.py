"""tunelens [PATH]            open the TUI
tunelens --json PATH...     print reports as JSON (no UI)"""

import argparse
import sys
from pathlib import Path

from tunelens import __version__


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="tunelens", description="Inspect audio files and libraries."
    )
    parser.add_argument("paths", nargs="*", type=Path, help="audio file or library folder")
    parser.add_argument(
        "--json", action="store_true", help="print JSON reports instead of opening the UI"
    )
    parser.add_argument("--version", action="version", version=f"tunelens {__version__}")
    args = parser.parse_args(argv)

    if args.json:
        from tunelens.export import to_json
        from tunelens.library import scan
        from tunelens.report import build_report
        from tunelens.toolchain import Toolchain

        if not args.paths:
            parser.error("--json needs at least one PATH")
        for root in args.paths:
            if not root.exists():
                parser.error(f"no such file or folder: {root}")
        files = [p for root in args.paths for p in scan(root)]
        if not files:
            parser.error("no supported audio files found in the given PATHs")
        toolchain = Toolchain.detect()
        reports = [build_report(p, toolchain) for p in files]
        # The shape depends only on the arguments, never on how many files a folder holds:
        # one file argument gives an object, anything else an array.
        single_file = len(args.paths) == 1 and args.paths[0].is_file()
        sys.stdout.reconfigure(encoding="utf-8")
        print(to_json(reports[0] if single_file else reports))
        return 0

    from tunelens.app import TuneLensApp

    if len(args.paths) > 1:
        parser.error("the UI opens one PATH at a time")
    TuneLensApp(args.paths[0] if args.paths else None).run()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
