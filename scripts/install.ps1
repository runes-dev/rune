$ErrorActionPreference = "Stop"

$version = if ($env:RUNE_VERSION) { $env:RUNE_VERSION } else { "0.3.0" }
$repository = if ($env:RUNE_REPO) { $env:RUNE_REPO } else { "https://github.com/runes-dev/rune" }
$root = if ($env:RUNE_INSTALL_DIR) { $env:RUNE_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA "Programs\rune" }

$asset = "rune-$version-windows-x86_64.zip"
$base = "$($repository.TrimEnd('/'))/releases/download/v$version"
$temporary = Join-Path ([System.IO.Path]::GetTempPath()) ("rune-install-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $temporary | Out-Null

function Get-RuneAsset {
    param([string] $Url, [string] $Destination)
    $uri = [Uri] $Url
    if ($uri.IsFile) {
        Copy-Item -Path $uri.LocalPath -Destination $Destination
    } else {
        Invoke-WebRequest -Uri $Url -OutFile $Destination
    }
}

try {
    $archive = Join-Path $temporary $asset
    $checksum = Join-Path $temporary "$asset.sha256"
    Write-Output "Downloading rune $version (windows-x86_64)..."
    Get-RuneAsset "$base/$asset" $archive
    Get-RuneAsset "$base/$asset.sha256" $checksum

    Write-Output "Verifying checksum..."
    $expected = (Get-Content $checksum).Split("  ")[0].ToLowerInvariant()
    $actual = (Get-FileHash -Algorithm SHA256 $archive).Hash.ToLowerInvariant()
    if ($expected -ne $actual) {
        throw "rune: checksum mismatch"
    }

    $expanded = Join-Path $temporary "expanded"
    Expand-Archive -Path $archive -DestinationPath $expanded
    $versionDir = Join-Path $root "versions\$version"
    $binDir = Join-Path $root "bin"
    New-Item -ItemType Directory -Path $versionDir -Force | Out-Null
    New-Item -ItemType Directory -Path $binDir -Force | Out-Null
    Copy-Item -Path (Join-Path $expanded "rune\*") -Destination $versionDir -Recurse -Force
    Copy-Item -Path (Join-Path $versionDir "bin\rune.exe") -Destination (Join-Path $binDir "rune.exe") -Force
    Copy-Item -Path (Join-Path $versionDir "bin\rx.exe") -Destination (Join-Path $binDir "rx.exe") -Force
    Copy-Item -Path (Join-Path $versionDir "bin\*.dll") -Destination $binDir

    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if (-not $userPath) { $userPath = "" }
    $entries = $userPath.Split(';')
    if (-not ($entries -contains $binDir)) {
        $newPath = if ($userPath) { "$userPath;$binDir" } else { $binDir }
        [Environment]::SetEnvironmentVariable("Path", $newPath, "User")
    }
    $env:Path = "$binDir;" + $env:Path.TrimEnd(';')

    Write-Output "rune $version installed to $binDir\rune.exe"
    Write-Output "rx $version installed to $binDir\rx.exe"
    Write-Output "Ready to use in this shell and new shells."
}
finally {
    Remove-Item -Path $temporary -Recurse -Force
}
