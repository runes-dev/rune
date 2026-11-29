import re

PATTERN = re.compile(r"^v?(\d+\.\d+\.\d+)$")


def bare(value: str) -> str:
    match = PATTERN.match(value)
    if match is None:
        raise ValueError(f"not a version tag: {value}")
    return match.group(1)
