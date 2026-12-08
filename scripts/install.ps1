<#
.SYNOPSIS
  Install guff from GitHub Releases (Windows).

.DESCRIPTION
  Downloads the Windows release archive for this machine's architecture,
  verifies its SHA-256 checksum against the published .sha256 asset, and
  installs guff.exe. Installation aborts — installing nothing — when the
  checksum asset is missing, malformed, or does not match.

  Usage:
    irm https://raw.githubusercontent.com/dakimura/guff/main/scripts/install.ps1 | iex
    .\install.ps1 [-Version v0.10.0] [-InstallDir C:\tools\guff]

  Set GITHUB_TOKEN or GH_TOKEN to a token with repo read access when
  downloading from a private repository.
#>
[CmdletBinding()]
param(
    # Release tag (v0.10.0 / 0.10.0) or "latest".
    [string]$Version = "latest",
    # Install directory. Default: $GUFF_INSTALL_DIR, else $HOME\.local\bin.
    [string]$InstallDir = ""
)

$ErrorActionPreference = "Stop"

# Windows PowerShell 5.1 defaults to TLS 1.0/1.1 on older builds; GitHub
# requires TLS 1.2+.
[Net.ServicePointManager]::SecurityProtocol =
    [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$Repo = "dakimura/guff"
$GitHubApi = "https://api.github.com"
$GitHubDl = "https://github.com"
$Token = if ($env:GITHUB_TOKEN) { $env:GITHUB_TOKEN } elseif ($env:GH_TOKEN) { $env:GH_TOKEN } else { "" }

if (-not $InstallDir) {
    $InstallDir = if ($env:GUFF_INSTALL_DIR) { $env:GUFF_INSTALL_DIR } else { Join-Path $HOME ".local\bin" }
}

if ($Version -ne "latest" -and -not $Version.StartsWith("v")) {
    $Version = "v$Version"
}

$arch = switch ($env:PROCESSOR_ARCHITECTURE) {
    "AMD64" { "amd64" }
    "ARM64" { "arm64" }
    default {
        Write-Error "unsupported architecture: $env:PROCESSOR_ARCHITECTURE"
        exit 1
    }
}

function Get-Headers([string]$Accept) {
    $headers = @{
        "Accept"                 = $Accept
        "X-GitHub-Api-Version"   = "2022-11-28"
        "User-Agent"             = "guff-install-ps1"
    }
    if ($Token) {
        $headers["Authorization"] = "Bearer $Token"
    }
    return $headers
}

function Save-Url([string]$Url, [string]$OutFile, [string]$Accept = "application/octet-stream") {
    Invoke-WebRequest -Uri $Url -OutFile $OutFile -Headers (Get-Headers $Accept) -UseBasicParsing
}

function Get-AssetName([string]$Tag) {
    "guff_$($Tag.TrimStart('v'))_windows_$arch.zip"
}

function Test-Checksum([string]$Archive, [string]$ChecksumFile) {
    $expected = ((Get-Content -Raw $ChecksumFile) -split '\s+')[0].Trim().ToLowerInvariant()
    if ($expected -notmatch '^[0-9a-f]{64}$') {
        throw "invalid SHA-256 checksum in $ChecksumFile"
    }
    $actual = (Get-FileHash -Path $Archive -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actual -ne $expected) {
        throw "checksum verification failed for $Archive`nexpected: $expected`nactual:   $actual"
    }
    Write-Host "Verified SHA-256 checksum for $(Split-Path -Leaf $Archive)"
}

$tmpDir = Join-Path ([IO.Path]::GetTempPath()) ("guff-install-" + [IO.Path]::GetRandomFileName())
New-Item -ItemType Directory -Path $tmpDir | Out-Null

try {
    $dest = $null
    $checksumDest = $null

    # Fast path: a pinned tag names its asset directly on the public
    # download host — one request, no API quota. A private repo answers
    # 404 here; the authenticated API path below then handles it.
    if ($Version -ne "latest") {
        $asset = Get-AssetName $Version
        $checksumAsset = "$asset.sha256"
        $url = "$GitHubDl/$Repo/releases/download/$Version/$asset"
        $checksumUrl = "$GitHubDl/$Repo/releases/download/$Version/$checksumAsset"
        Write-Host "Downloading $url"
        try {
            Save-Url $url (Join-Path $tmpDir $asset)
            Save-Url $checksumUrl (Join-Path $tmpDir $checksumAsset)
            $dest = Join-Path $tmpDir $asset
            $checksumDest = Join-Path $tmpDir $checksumAsset
        } catch {
            Write-Host "direct download unavailable, falling back to the release API..."
        }
    }

    if (-not $dest) {
        $releaseUrl = if ($Version -eq "latest") {
            "$GitHubApi/repos/$Repo/releases/latest"
        } else {
            "$GitHubApi/repos/$Repo/releases/tags/$Version"
        }
        if ($Version -eq "latest") { Write-Host "Resolving latest release..." }
        try {
            $release = Invoke-RestMethod -Uri $releaseUrl -Headers (Get-Headers "application/vnd.github+json")
        } catch {
            throw "failed to fetch release metadata (private repo? set GITHUB_TOKEN): $($_.Exception.Message)"
        }
        $Version = $release.tag_name
        if (-not $Version) { throw "failed to parse release tag" }

        $asset = Get-AssetName $Version
        $checksumAsset = "$asset.sha256"
        $dest = Join-Path $tmpDir $asset
        $checksumDest = Join-Path $tmpDir $checksumAsset

        $assetId = ($release.assets | Where-Object { $_.name -eq $asset } | Select-Object -First 1).id
        $checksumId = ($release.assets | Where-Object { $_.name -eq $checksumAsset } | Select-Object -First 1).id

        if ($assetId) {
            Write-Host "Downloading $asset (id $assetId)"
            Save-Url "$GitHubApi/repos/$Repo/releases/assets/$assetId" $dest
        } else {
            $url = "$GitHubDl/$Repo/releases/download/$Version/$asset"
            Write-Host "Downloading $url"
            try { Save-Url $url $dest } catch {
                throw "download failed; if the repo is private set GITHUB_TOKEN / GH_TOKEN"
            }
        }

        if ($checksumId) {
            Write-Host "Downloading $checksumAsset (id $checksumId)"
            Save-Url "$GitHubApi/repos/$Repo/releases/assets/$checksumId" $checksumDest
        } else {
            $checksumUrl = "$GitHubDl/$Repo/releases/download/$Version/$checksumAsset"
            Write-Host "Downloading $checksumUrl"
            try { Save-Url $checksumUrl $checksumDest } catch {
                throw "checksum download failed; refusing to install an unverified archive"
            }
        }
    }

    Test-Checksum $dest $checksumDest

    Write-Host "Extracting..."
    Expand-Archive -Path $dest -DestinationPath $tmpDir -Force
    $binary = Join-Path $tmpDir "guff.exe"
    if (-not (Test-Path $binary)) {
        throw "archive did not contain guff.exe"
    }

    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    $installed = Join-Path $InstallDir "guff.exe"
    Copy-Item $binary $installed -Force
    Write-Host "Installed $installed ($Version)"
    & $installed version --short
    if ($LASTEXITCODE -ne 0) { & $installed version }

    # PATH guidance: the install directory is useless until shells can
    # find guff.exe. Print the exact command instead of silently editing
    # the user's environment.
    $onPath = ($env:Path -split ';') -contains $InstallDir
    if (-not $onPath) {
        Write-Host ""
        Write-Host "$InstallDir is not on your PATH. Add it for future shells with:"
        Write-Host "  [Environment]::SetEnvironmentVariable('Path', `"$InstallDir;`$env:Path`", 'User')"
        Write-Host "then open a new terminal. For this session only:"
        Write-Host "  `$env:Path = `"$InstallDir;`$env:Path`""
    }
} finally {
    Remove-Item -Recurse -Force $tmpDir -ErrorAction SilentlyContinue
}
