import argparse
import gzip
import io
import pathlib
import tarfile
from dataclasses import dataclass

from . import assets, checksums, targets, version as versions

MAINTAINER = "Espoir Loemba <Espoir-Loem@users.noreply.github.com>"
DESCRIPTION = "Ahead of time Python compiler and runtime"
DETAIL = "rune compiles a supported subset of Python to a native binary, caches it, and runs it."
RUNTIME_DIR = "usr/lib/rune/runtime"


@dataclass(frozen=True)
class Entry:
    """One member of the data archive: a directory, a regular file or a symlink."""

    mode: int
    data: bytes = b""
    link: str = ""
    directory: bool = False


def control(version: str, architecture: str = "amd64") -> str:
    return (
        "Package: rune\n"
        f"Version: {version}\n"
        "Section: devel\n"
        "Priority: optional\n"
        f"Architecture: {architecture}\n"
        f"Maintainer: {MAINTAINER}\n"
        f"Description: {DESCRIPTION}\n"
        f" {DETAIL}\n"
    )


def tar_entries(files: dict[str, Entry]) -> bytes:
    entries = parent_directories(files)
    entries.update(files)
    buffer = io.BytesIO()
    with gzip.GzipFile(fileobj=buffer, mode="wb", mtime=0) as compressed:
        with tarfile.open(fileobj=compressed, mode="w") as archive:
            for name in sorted(entries):
                add_member(archive, name, entries[name])
    return buffer.getvalue()


def parent_directories(files: dict[str, Entry]) -> dict[str, Entry]:
    directories: dict[str, Entry] = {}
    for name in files:
        for parent in pathlib.PurePosixPath(name).parents:
            if str(parent) in (".", "/"):
                continue
            directories[f"./{parent}"] = Entry(0o755, directory=True)
    return directories


def add_member(archive: tarfile.TarFile, name: str, entry: Entry) -> None:
    info = tarfile.TarInfo(name)
    info.mtime = 0
    info.mode = entry.mode
    info.uid = 0
    info.gid = 0
    info.uname = ""
    info.gname = ""
    if entry.directory:
        info.type = tarfile.DIRTYPE
        archive.addfile(info)
        return
    if entry.link:
        info.type = tarfile.SYMTYPE
        info.linkname = entry.link
        archive.addfile(info)
        return
    info.size = len(entry.data)
    archive.addfile(info, io.BytesIO(entry.data))


def tar_bytes(files: dict[str, bytes], mode: int) -> bytes:
    return tar_entries({name: Entry(mode, payload) for name, payload in files.items()})


def runtime_mode(name: str) -> int:
    path = pathlib.PurePosixPath(name)
    if "bin" in path.parts or ".so" in path.name:
        return 0o755
    return 0o644


def ar_archive(members: list[tuple[str, bytes]]) -> bytes:
    data = b"!<arch>\n"
    for name, payload in members:
        header = (
            name.ljust(16).encode("ascii")
            + "0".ljust(12).encode("ascii")
            + "0".ljust(6).encode("ascii")
            + "0".ljust(6).encode("ascii")
            + "100644".ljust(8).encode("ascii")
            + str(len(payload)).ljust(10).encode("ascii")
            + b"`\n"
        )
        data += header + payload + (b"\n" if len(payload) % 2 else b"")
    return data


def ar_members(data: bytes) -> list[tuple[str, bytes]]:
    if not data.startswith(b"!<arch>\n"):
        raise ValueError("not an ar archive")
    members: list[tuple[str, bytes]] = []
    offset = 8
    while offset < len(data):
        header = data[offset : offset + 60]
        name = header[:16].decode("ascii").strip()
        size = int(header[48:58].decode("ascii").strip())
        start = offset + 60
        members.append((name, data[start : start + size]))
        offset = start + size + (size % 2)
    return members


def package(
    version: str,
    binaries: dict[str, bytes],
    runtime: dict[str, Entry] | None = None,
) -> bytes:
    metadata = tar_bytes({"./control": control(version).encode("utf-8")}, 0o644)
    files = {f"./{name}": Entry(0o755, payload) for name, payload in binaries.items()}
    for name, entry in (runtime or {}).items():
        files[f"./{name}"] = Entry(runtime_mode(name), entry.data, entry.link)
    return ar_archive([
        ("debian-binary", b"2.0\n"),
        ("control.tar.gz", metadata),
        ("data.tar.gz", tar_entries(files)),
    ])


def archive_path(name: str) -> pathlib.PurePosixPath:
    return pathlib.PurePosixPath(name.removeprefix("./"))


def extract_tree(archive: pathlib.Path, directory: str) -> dict[str, Entry]:
    entries: dict[str, Entry] = {}
    with tarfile.open(archive, "r:gz") as contents:
        for member in contents.getmembers():
            path = archive_path(member.name)
            if path.parts[:2] != ("rune", directory) or member.isdir():
                continue
            relative = "/".join(path.parts[2:])
            if member.issym():
                entries[relative] = Entry(0o777, link=member.linkname)
                continue
            extracted = contents.extractfile(member)
            if extracted is not None:
                entries[relative] = Entry(runtime_mode(relative), extracted.read())
    return entries


def extract_binaries(archive: pathlib.Path) -> dict[str, bytes]:
    binaries = {
        f"usr/bin/{name}": entry.data
        for name, entry in extract_tree(archive, "bin").items()
    }
    if set(binaries) != {"usr/bin/rune", "usr/bin/rx"}:
        raise ValueError("archive does not contain rune and rx")
    return binaries


def extract_runtime(archive: pathlib.Path) -> dict[str, Entry]:
    return {
        f"{RUNTIME_DIR}/{name}": entry for name, entry in extract_tree(archive, "runtime").items()
    }


def build_deb(
    archive: pathlib.Path,
    out_dir: pathlib.Path,
    version: str | None = None,
) -> pathlib.Path:
    source = pathlib.Path(archive)
    binaries = extract_binaries(source)
    runtime = extract_runtime(source)
    if not runtime:
        raise ValueError("archive does not contain the runtime")
    release = version or source.name.removeprefix("rune-").split("-", 1)[0]
    destination = pathlib.Path(out_dir)
    destination.mkdir(parents=True, exist_ok=True)
    name = assets.name(release, targets.LINUX).replace(".tar.gz", ".deb")
    result = destination / name
    result.write_bytes(package(release, binaries, runtime))
    return result


def write_checksum(path: pathlib.Path) -> pathlib.Path:
    digest = checksums.digest(path.read_bytes())
    result = path.with_name(f"{path.name}.sha256")
    result.write_text(checksums.line(digest, path.name) + "\n", encoding="utf-8")
    return result


def main() -> None:
    parser = argparse.ArgumentParser(description="Build a Debian package from a Linux archive")
    parser.add_argument("--version", required=True)
    parser.add_argument("--dist", required=True)
    parser.add_argument("--out-dir", required=True)
    arguments = parser.parse_args()
    release = versions.bare(arguments.version)
    archive = pathlib.Path(arguments.dist) / assets.name(release, targets.LINUX)
    result = build_deb(archive, pathlib.Path(arguments.out_dir), release)
    checksum = write_checksum(result)
    print(result.name)
    print(checksum.name)


if __name__ == "__main__":
    main()
