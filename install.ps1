# dalvikvm installer. Version-agnostic: latest.json names the release.
# Direct release downloads only; never the GitHub API, never a source build.
$ErrorActionPreference = "Stop"

$ManifestUrl = if ($env:DALVIKVM_MANIFEST_URL) { $env:DALVIKVM_MANIFEST_URL } else { "https://farhaanaliii.github.io/dalvikvm/latest.json" }
$BaseUrl = if ($env:DALVIKVM_BASE_URL) { $env:DALVIKVM_BASE_URL } else { "https://github.com/farhaanaliii/dalvikvm/releases/download" }
$InstallDir = if ($env:DALVIKVM_INSTALL_DIR) { $env:DALVIKVM_INSTALL_DIR } else { Join-Path $env:USERPROFILE ".local\bin" }

function Fail($Message) { Write-Error "dalvikvm installer: $Message"; exit 1 }

$arch = $env:PROCESSOR_ARCHITECTURE
if ($arch -ne "AMD64") { Fail "unsupported CPU: $arch (only windows-x64 is published)" }
$platform = "windows-x64"

$tmp = Join-Path ([IO.Path]::GetTempPath()) ("dalvikvm-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    if ($env:DALVIKVM_VERSION) {
        $version = $env:DALVIKVM_VERSION.TrimStart("v")
        $asset = "dalvikvm-v$version-$platform.zip"
        $url = "$BaseUrl/v$version/$asset"
        $shaText = (Invoke-WebRequest -UseBasicParsing "$url.sha256").Content
        $sha = ($shaText -split "\s+")[0]
    } else {
        # Cache-bust inside the script; the user command stays clean.
        $sep = if ($ManifestUrl.Contains("?")) { "&" } else { "?" }
        $stamp = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
        $manifest = Invoke-RestMethod "$ManifestUrl${sep}t=$stamp"
        $version = $manifest.version
        $entry = $manifest.assets.$platform
        if (-not $entry) { Fail "no $platform asset in manifest" }
        $url = $entry.url
        $sha = $entry.sha256
        $asset = [IO.Path]::GetFileName(([Uri]$url).AbsolutePath)
    }

    if (-not $version) { Fail "manifest has no version" }
    if ($url -match "api\.github\.com") { Fail "manifest must use direct release URLs" }
    if ($sha -notmatch "^[0-9a-fA-F]{64}$") { Fail "manifest has no valid SHA256 for $platform" }

    Write-Host "Downloading dalvikvm $version ($platform)"
    $archive = Join-Path $tmp $asset
    Invoke-WebRequest -UseBasicParsing $url -OutFile $archive

    $actual = (Get-FileHash $archive -Algorithm SHA256).Hash
    if ($actual -ne $sha) { Fail "SHA256 mismatch for $asset; not installing" }

    $extract = Join-Path $tmp "extract"
    Expand-Archive $archive -DestinationPath $extract
    $binary = Get-ChildItem $extract -Recurse -Filter "dalvikvm.exe" | Select-Object -First 1
    if (-not $binary) { Fail "archive contains no dalvikvm.exe" }

    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    Copy-Item $binary.FullName (Join-Path $InstallDir "dalvikvm.exe") -Force

    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if (($userPath -split ";") -notcontains $InstallDir) {
        [Environment]::SetEnvironmentVariable("Path", "$InstallDir;$userPath", "User")
        Write-Host "Added $InstallDir to your user PATH; restart your terminal."
    }
    if (($env:Path -split ";") -notcontains $InstallDir) { $env:Path = "$InstallDir;$env:Path" }

    & (Join-Path $InstallDir "dalvikvm.exe") -version
    Write-Host "Installed dalvikvm $version to $InstallDir\dalvikvm.exe"
} finally {
    Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
}
