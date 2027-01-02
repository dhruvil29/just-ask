"""Run Just Ask CLI or Desktop App (`python3 -m just_ask`)."""

import sys

from freefall.cli import main as cli_main


def main() -> None:
    if len(sys.argv) >= 2 and sys.argv[1] in ("gui", "app"):
        from freefall.desktop_app import main as gui_main

        gui_main()
    else:
        cli_main()


if __name__ == "__main__":
    main()
