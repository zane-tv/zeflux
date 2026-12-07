param(
    [string]$Version = $(if ($env:VERSION) { $env:VERSION } else { "" }),
    [string]$TargetTriple = $(if ($env:TARGET_TRIPLE) { $env:TARGET_TRIPLE } else { "" }),
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoRoot = Split-Path -Parent $ScriptDir
$DistDir = Join-Path $RepoRoot "dist"

if ([string]::IsNullOrWhiteSpace($Version)) {
    $CargoToml = Get-Content (Join-Path $RepoRoot "Cargo.toml") -Raw
    if ($CargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
        $Version = $Matches[1]
    } else {
        $Version = "0.3.0"
    }
}

$CleanVersion = $Version.TrimStart("v")
$ToolsTarget = if ($TargetTriple -ne "") { $TargetTriple } else { "x86_64-pc-windows-msvc" }

function Resolve-IsccPath {
    $Cmd = Get-Command iscc -ErrorAction SilentlyContinue
    if ($Cmd) {
        return $Cmd.Source
    }

    $Candidates = @(
        "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
        "C:\Program Files\Inno Setup 6\ISCC.exe",
        (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe")
    )
    foreach ($Path in $Candidates) {
        if ($Path -and (Test-Path $Path)) {
            return $Path
        }
    }

    if (Get-Command choco -ErrorAction SilentlyContinue) {
        Write-Host "    Installing Inno Setup 6 via Chocolatey..."
        choco install innosetup -y --no-progress
        foreach ($Path in $Candidates) {
            if ($Path -and (Test-Path $Path)) {
                return $Path
            }
        }
    }

    throw "Inno Setup compiler (ISCC.exe) not found. Install Inno Setup 6 to build the Windows installer."
}

Push-Location $RepoRoot
try {
    if (-not $SkipBuild) {
        if ($TargetTriple -ne "") {
            Write-Host "==> [1/4] Building Windows release binary (target $TargetTriple)..."
            cargo build --release --locked --target $TargetTriple -p zeflux-app
        } else {
            Write-Host "==> [1/4] Building Windows release binary..."
            cargo build --release --locked -p zeflux-app
        }
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build failed with exit code $LASTEXITCODE"
        }
    } else {
        Write-Host "==> [1/4] Using prebuilt Windows release binary..."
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

    $BaseName = "Zeflux-$CleanVersion-windows-x86_64"
    $ExeOut = Join-Path $DistDir "$BaseName.exe"
    $ZipOut = Join-Path $DistDir "$BaseName.zip"

    $StageDir = Join-Path ([System.IO.Path]::GetTempPath()) ("zeflux-win-pkg-" + [System.Guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Force -Path $StageDir | Out-Null
    try {
        Write-Host "==> [2/4] Staging All-in-One Windows bundle (Zeflux.exe + bundled media tools)..."
        Copy-Item -Force $BinPath (Join-Path $StageDir "Zeflux.exe")
        Copy-Item -Force (Join-Path $RepoRoot "LICENSE") (Join-Path $StageDir "LICENSE")
        Copy-Item -Force (Join-Path $RepoRoot "README.md") (Join-Path $StageDir "README.md")

        $StageBinDir = Join-Path $StageDir "bin"
        New-Item -ItemType Directory -Force -Path $StageBinDir | Out-Null
        if ($env:BUNDLE_RUNTIME_TOOLS -ne "0") {
            & (Join-Path $ScriptDir "fetch-runtime-tools.ps1") `
                -TargetTriple $ToolsTarget `
                -OutDir $StageBinDir
            $RequiredTools = @("ffmpeg.exe", "ffprobe.exe", "FFMPEG-LICENSE.txt")
            if ($env:INCLUDE_YTDLP -eq "1") {
                $RequiredTools += @("yt-dlp.exe", "_internal")
            }
            foreach ($Required in $RequiredTools) {
                $ToolPath = Join-Path $StageBinDir $Required
                if (-not (Test-Path $ToolPath)) {
                    throw "Expected bundled tool missing from staging directory: $ToolPath"
                }
            }
        }

        Write-Host "==> [3/4] Building Portable ZIP ($ZipOut) & Inno Setup Installer ($ExeOut)..."
        if (Test-Path $ZipOut) {
            Remove-Item -Force $ZipOut
        }
        Compress-Archive -Path (Join-Path $StageDir "*") -DestinationPath $ZipOut -CompressionLevel Optimal -Force

        if (Test-Path $ExeOut) {
            Remove-Item -Force $ExeOut
        }
        $IsccPath = Resolve-IsccPath
        $IssPath = Join-Path $ScriptDir "zeflux-installer.iss"
        & $IsccPath `
            "/DMyAppVersion=$CleanVersion" `
            "/DStageDir=$StageDir" `
            "/DOutputDir=$DistDir" `
            "/DOutputBaseFilename=$BaseName" `
            "/DRepoRoot=$RepoRoot" `
            $IssPath
        if ($LASTEXITCODE -ne 0) {
            throw "Inno Setup (ISCC.exe) failed with exit code $LASTEXITCODE"
        }

        if (-not (Test-Path $ExeOut)) {
            throw "Expected Inno Setup installer was not produced at $ExeOut"
        }
    } finally {
        if (Test-Path $StageDir) {
            Remove-Item -Recurse -Force $StageDir
        }
    }

    Write-Host "==> [4/4] Package summary & SHA-256:"
    foreach ($Artifact in @($ExeOut, $ZipOut)) {
        $Item = Get-Item $Artifact
        $Hash = (Get-FileHash -Algorithm SHA256 $Artifact).Hash.ToLowerInvariant()
        $SizeMB = [Math]::Round($Item.Length / 1MB, 2)
        Write-Host ("{0}  {1} ({2} MiB)" -f $Hash, $Item.Name, $SizeMB)
    }
} finally {
    Pop-Location
}
