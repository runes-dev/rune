import argparse
import gzip
import io
import pathlib
import tarfile

from . import assets, checksums, targets, version as versions

MAINTAINER = "Espoir Loemba <Espoir-Loem@users.noreply.github.com>"
DESCRIPTION = "Ahead of time Python compiler and runtime"
DETAIL = "rune compiles a supported subset of Python to a native binary, caches it, and runs it."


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


def tar_bytes(files: dict[str, bytes], mode: int) -> bytes:
    buffer = io.BytesIO()
    with gzip.GzipFile(fileobj=buffer, mode="wb", mtime=0) as compressed:
        with tarfile.open(fileobj=compressed, mode="w") as archive:
            for name in sorted(files):
                payload = files[name]
                info = tarfile.TarInfo(name)
                info.size = len(payload)
                info.mtime = 0
                info.mode = mode
                info.uid = 0
                info.gid = 0
                info.uname = ""
                info.gname = ""
                archive.addfile(info, io.BytesIO(payload))
    return buffer.getvalue()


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


def package(version: str, binaries: dict[str, bytes]) -> bytes:
    metadata = tar_bytes({"./control": control(version).encode("utf-8")}, 0o644)
    payload = tar_bytes({f"./{name}": data for name, data in binaries.items()}, 0o755)
    return ar_archive([
        ("debian-binary", b"2.0\n"),
        ("control.tar.gz", metadata),
        ("data.tar.gz", payload),
    ])


def extract_binaries(archive: pathlib.Path) -> dict[str, bytes]:
    binaries: dict[str, bytes] = {}
    with tarfile.open(archive, "r:gz") as contents:
        for member in contents.getmembers():
            if not member.isfile() or "/bin/" not in member.name:
                continue
            extracted = contents.extractfile(member)
            if extracted is None:
                continue
            binaries[f"usr/bin/{pathlib.PurePosixPath(member.name).name}"] = extracted.read()
    if set(binaries) != {"usr/bin/rune", "usr/bin/rx"}:
        raise ValueError("archive does not contain rune and rx")
    return binaries


def build_deb(
    archive: pathlib.Path,
    out_dir: pathlib.Path,
    version: str | None = None,
) -> pathlib.Path:
    source = pathlib.Path(archive)
    release = version or source.name.removeprefix("rune-").split("-", 1)[0]
    destination = pathlib.Path(out_dir)
    destination.mkdir(parents=True, exist_ok=True)
    name = assets.name(release, targets.LINUX).replace(".tar.gz", ".deb")
    result = destination / name
    result.write_bytes(package(release, extract_binaries(source)))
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
