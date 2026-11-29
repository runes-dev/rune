import pathlib


def root(home: pathlib.Path) -> pathlib.Path:
    return home / ".rune"


def version_dir(home: pathlib.Path, version: str) -> pathlib.Path:
    return root(home) / "versions" / version


def bin_dir(home: pathlib.Path) -> pathlib.Path:
    return root(home) / "bin"


def binary_name(operating_system: str) -> str:
    if operating_system == "windows":
        return "rune.exe"
    return "rune"


def alias_name(operating_system: str) -> str:
    if operating_system == "windows":
        return "rx.exe"
    return "rx"


def command_hint(home: pathlib.Path) -> str:
    return f"export PATH={bin_dir(home).as_posix()}:$PATH"
