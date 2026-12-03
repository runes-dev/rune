import argparse
import pathlib
import shutil
import tarfile
import zipfile

from . import assets, build, checksums, runtime, targets, version as versions

ROOT = pathlib.Path(__file__).resolve().parents[2]


def build_archive(
    root: pathlib.Path,
    version: str,
    target: targets.Target,
    out_dir: pathlib.Path,
    runtime_dir: pathlib.Path | None = None,
) -> pathlib.Path:
    source = build.binary_path(root, target)
    if not source.is_file():
        raise FileNotFoundError(source)
    if runtime_dir is None:
        runtime_dir = runtime.ensure(root, target)
    out_dir = pathlib.Path(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    stage = stage_tree(root, target, out_dir, runtime_dir)
    archive = out_dir / assets.name(version, target)
    if target.ext == "zip":
        write_zip(stage, archive)
    else:
        write_tar(stage, archive)
    shutil.rmtree(stage.parent)
    return archive


def stage_tree(
    root: pathlib.Path,
    target: targets.Target,
    out_dir: pathlib.Path,
    runtime_dir: pathlib.Path,
) -> pathlib.Path:
    stage = out_dir / "stage" / "rune"
    binary = stage / build.stage_binary_name(target)
    binary.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(build.binary_path(root, target), binary)
    shutil.copy2(build.alias_path(root, target), stage / build.stage_alias_name(target))
    for library in runtime.loader_libraries(runtime_dir, target):
        shutil.copy2(library, binary.parent / library.name)
    for document in ("README.md", "LICENSE"):
        shutil.copy2(root / document, stage / document)
    runtime.stage(runtime_dir, stage / "runtime", target)
    return stage


def write_tar(stage: pathlib.Path, archive: pathlib.Path) -> None:
    with tarfile.open(archive, "w:gz") as contents:
        contents.add(stage, arcname="rune")


def write_zip(stage: pathlib.Path, archive: pathlib.Path) -> None:
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as contents:
        for path in sorted(stage.rglob("*")):
            if path.is_file():
                contents.write(path, f"rune/{path.relative_to(stage).as_posix()}")


def write_checksum(archive: pathlib.Path) -> pathlib.Path:
    value = checksums.line(checksums.digest(archive.read_bytes()), archive.name)
    path = archive.with_name(f"{archive.name}.sha256")
    path.write_text(value + "\n", encoding="utf-8")
    return path


def main() -> None:
    parser = argparse.ArgumentParser(description="Package a built binary for one target")
    parser.add_argument("--version", required=True)
    parser.add_argument("--target", required=True)
    parser.add_argument("--out-dir", required=True)
    arguments = parser.parse_args()
    target = targets.by_triple(arguments.target)
    release_version = versions.bare(arguments.version)
    archive = build_archive(ROOT, release_version, target, pathlib.Path(arguments.out_dir))
    checksum = write_checksum(archive)
    print(archive.name)
    print(checksum.name)


if __name__ == "__main__":
    main()
