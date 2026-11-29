from dataclasses import dataclass


@dataclass(frozen=True)
class Target:
    os: str
    arch: str
    triple: str
    ext: str


LINUX = Target("linux", "x86_64", "x86_64-unknown-linux-gnu", "tar.gz")
MACOS_X86 = Target("macos", "x86_64", "x86_64-apple-darwin", "tar.gz")
MACOS_ARM = Target("macos", "arm64", "aarch64-apple-darwin", "tar.gz")
WINDOWS = Target("windows", "x86_64", "x86_64-pc-windows-msvc", "zip")


def all() -> tuple[Target, ...]:
    return (LINUX, MACOS_X86, MACOS_ARM, WINDOWS)


def by_triple(value: str) -> Target:
    for target in all():
        if target.triple == value:
            return target
    raise ValueError(f"unsupported target: {value}")


def for_platform(system: str, machine: str) -> Target:
    operating_system = normalize_os(system)
    architecture = normalize_arch(machine)
    for target in all():
        if target.os == operating_system and target.arch == architecture:
            return target
    raise ValueError(f"unsupported platform: {system} {machine}")


def normalize_os(system: str) -> str:
    value = system.lower()
    if value.startswith("linux"):
        return "linux"
    if value.startswith("darwin"):
        return "macos"
    if value.startswith(("windows", "mingw", "msys")):
        return "windows"
    raise ValueError(f"unsupported system: {system}")


def normalize_arch(machine: str) -> str:
    value = machine.lower()
    if value in {"x86_64", "amd64"}:
        return "x86_64"
    if value in {"arm64", "aarch64"}:
        return "arm64"
    raise ValueError(f"unsupported architecture: {machine}")
