# Kakusu installer for Windows (x86_64).
# Usage:
#   irm https://raw.githubusercontent.com/7Eshaan/Kakusu/main/install.ps1 | iex
# Optional environment variables:
#   $env:KAKUSU_VERSION      Specific release tag (e.g. v0.2.0); defaults to latest
#   $env:KAKUSU_INSTALL_DIR  Install directory (default: $env:LOCALAPPDATA\Kakusu\bin)

$ErrorActionPreference = "Stop"

$Repo = "7Eshaan/Kakusu"
$Target = "x86_64-pc-windows-msvc"
$InstallDir = if ($env:KAKUSU_INSTALL_DIR) { $env:KAKUSU_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA "Kakusu\bin" }

function Resolve-Version {
    if ($env:KAKUSU_VERSION) {
        return $env:KAKUSU_VERSION
    }
    $release = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/latest" -Headers @{ "User-Agent" = "kakusu-installer" }
    if (-not $release.tag_name) {
        throw "Could not resolve latest Kakusu release tag; set `$env:KAKUSU_VERSION = 'v0.2.0' and retry."
    }
    return $release.tag_name
}

$Version = Resolve-Version
if ($Version -cnotmatch '^[a-zA-Z0-9._+-]+\z') {
    throw "Invalid Kakusu release tag."
}
$Archive = "kakusu-$Version-$Target.zip"
$BaseUrl = "https://github.com/$Repo/releases/download/$Version"

$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("kakusu-install-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $TmpDir | Out-Null

try {
    $ArchivePath = Join-Path $TmpDir $Archive
    $SumsPath = Join-Path $TmpDir "SHA256SUMS.txt"

    Write-Host "kakusu: downloading Kakusu $Version ($Target) ..."
    Invoke-WebRequest -Uri "$BaseUrl/$Archive" -OutFile $ArchivePath
    Invoke-WebRequest -Uri "$BaseUrl/SHA256SUMS.txt" -OutFile $SumsPath

    $EntryPattern = '^[a-fA-F0-9]{64}\s+\*?' + [regex]::Escape($Archive) + '$'
    $ExpectedLine = Get-Content $SumsPath | Where-Object { $_ -cmatch $EntryPattern } | Select-Object -First 1
    if (-not $ExpectedLine) {
        throw "Checksum entry for $Archive not found in SHA256SUMS.txt"
    }
    $Expected = ($ExpectedLine -split "\s+")[0].ToLowerInvariant()
    $Actual = (Get-FileHash -Path $ArchivePath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($Actual -ne $Expected) {
        throw "SHA-256 verification failed!`n  expected: $Expected`n  actual:   $Actual"
    }
    Write-Host "kakusu: verified SHA-256 ($($Actual.Substring(0, 12))...)"

    Expand-Archive -Path $ArchivePath -DestinationPath $TmpDir -Force
    $Stage = Join-Path $TmpDir "kakusu-$Version-$Target"

    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    Copy-Item (Join-Path $Stage "kakusu.exe") (Join-Path $InstallDir "kakusu.exe") -Force
    Copy-Item (Join-Path $Stage "kakusu-app.exe") (Join-Path $InstallDir "kakusu-app.exe") -Force

    $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if (-not ($UserPath -split ";" | Where-Object { $_ -eq $InstallDir })) {
        $NewPath = if ($UserPath) { "$UserPath;$InstallDir" } else { $InstallDir }
        [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
        Write-Host "kakusu: added $InstallDir to your User PATH (restart terminal to pick up)"
    }

    Write-Host "kakusu: installed kakusu.exe and kakusu-app.exe -> $InstallDir"
    Write-Host "kakusu: run 'kakusu-app' for the desktop app or 'kakusu --help' for the CLI"
}
finally {
    Remove-Item -Recurse -Force $TmpDir -ErrorAction SilentlyContinue
}
