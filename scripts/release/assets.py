from .targets import Target


def name(version: str, target: Target) -> str:
    return f"rune-{version}-{target.os}-{target.arch}.{target.ext}"


def checksum_name(version: str, target: Target) -> str:
    return f"{name(version, target)}.sha256"


def release_url(repository: str, version: str, asset: str) -> str:
    base = repository.rstrip("/")
    return f"{base}/releases/download/v{version}/{asset}"
