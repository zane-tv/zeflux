param(
    [string]$Version = $(if ($env:VERSION) { $env:VERSION } else { "0.2.0" }),
    [string]$TargetTriple = $(if ($env:TARGET_TRIPLE) { $env:TARGET_TRIPLE } else { "" }),
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"

$CleanVersion = $Version.TrimStart("v")
$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoRoot = Split-Path -Parent $ScriptDir
$DistDir = Join-Path $RepoRoot "dist"

Push-Location $RepoRoot
try {
    if (-not $SkipBuild) {
        if ($TargetTriple -ne "") {
            Write-Host "==> [1/3] Building Windows release binary (target $TargetTriple)..."
            cargo build --release --locked --target $TargetTriple -p zeflux-app
        } else {
            Write-Host "==> [1/3] Building Windows release binary..."
            cargo build --release --locked -p zeflux-app
        }
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build failed with exit code $LASTEXITCODE"
        }
    } else {
        Write-Host "==> [1/3] Using prebuilt Windows release binary..."
    }

    if ($TargetTriple -ne "") {
        $BinPath = Join-Path $RepoRoot "target\$TargetTriple\release\zeflux.exe"
    } else {
        $BinPath = Join-Path $RepoRoot "target\release\zeflux.exe"
    }

    if (-not (Test-Path $BinPath)) {
        throw "Release binary not found at $BinPath"
    }

    New-Item -ItemType Directory -Force -Path $DistDir | Out-Null

    $ExeOut = Join-Path $DistDir "Zeflux-$CleanVersion-windows-x86_64.exe"
    $ZipOut = Join-Path $DistDir "Zeflux-$CleanVersion-windows-x86_64.zip"

    Write-Host "==> [2/3] Staging standalone EXE and portable ZIP..."
    Copy-Item -Force $BinPath $ExeOut

    $StageDir = Join-Path ([System.IO.Path]::GetTempPath()) ("zeflux-win-pkg-" + [System.Guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Force -Path $StageDir | Out-Null
    try {
        Copy-Item -Force $BinPath (Join-Path $StageDir "Zeflux.exe")
        Copy-Item -Force (Join-Path $RepoRoot "LICENSE") (Join-Path $StageDir "LICENSE")
        Copy-Item -Force (Join-Path $RepoRoot "README.md") (Join-Path $StageDir "README.md")

        if (Test-Path $ZipOut) {
            Remove-Item -Force $ZipOut
        }
        Compress-Archive -Path (Join-Path $StageDir "*") -DestinationPath $ZipOut -CompressionLevel Optimal -Force
    } finally {
        if (Test-Path $StageDir) {
            Remove-Item -Recurse -Force $StageDir
        }
    }

    Write-Host "==> [3/3] Package summary & SHA-256:"
    foreach ($Artifact in @($ExeOut, $ZipOut)) {
        $Item = Get-Item $Artifact
        $Hash = (Get-FileHash -Algorithm SHA256 $Artifact).Hash.ToLowerInvariant()
        $SizeMB = [Math]::Round($Item.Length / 1MB, 2)
        Write-Host ("{0}  {1} ({2} MiB)" -f $Hash, $Item.Name, $SizeMB)
    }
} finally {
    Pop-Location
}
