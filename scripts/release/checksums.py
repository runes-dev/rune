import hashlib

HEX = frozenset("0123456789abcdef")


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def line(value: str, asset: str) -> str:
    validate(value)
    return f"{value}  {asset}"


def parse(text: str) -> dict[str, str]:
    result: dict[str, str] = {}
    for raw in text.splitlines():
        if not raw.strip():
            continue
        parts = raw.split("  ")
        if len(parts) != 2:
            raise ValueError(f"malformed checksum line: {raw}")
        value, asset = parts
        validate(value)
        result[asset] = value
    return result


def verify(data: bytes, expected: str) -> bool:
    return digest(data) == expected.lower()


def validate(value: str) -> None:
    if len(value) != 64 or any(character not in HEX for character in value.lower()):
        raise ValueError(f"invalid SHA256 digest: {value}")
