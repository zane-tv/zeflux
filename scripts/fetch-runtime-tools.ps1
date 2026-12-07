param(
    [string]$TargetTriple = "x86_64-pc-windows-msvc",
    [Parameter(Mandatory = $true)]
    [string]$OutDir,
    [string]$CacheRoot = ""
)

$ErrorActionPreference = "Stop"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoRoot = Split-Path -Parent $ScriptDir

if ($TargetTriple -ne "x86_64-pc-windows-msvc") {
    throw "Unsupported target triple '$TargetTriple' for Windows runtime tool fetcher."
}

$FfmpegStaticTag = "b6.1.1"
$FfmpegBaseUrl = "https://github.com/eugeneware/ffmpeg-static/releases/download/$FfmpegStaticTag"
$YtDlpBaseUrl = "https://github.com/yt-dlp/yt-dlp/releases/latest/download"
$MinBinaryBytes = 1048576

if ([string]::IsNullOrWhiteSpace($CacheRoot)) {
    if (-not [string]::IsNullOrWhiteSpace($env:ZEFLUX_TOOLS_CACHE_DIR)) {
        $CacheRoot = $env:ZEFLUX_TOOLS_CACHE_DIR
    } else {
        $CacheRoot = Join-Path $RepoRoot ".cache\runtime-tools"
    }
}

$CacheDir = Join-Path $CacheRoot $TargetTriple
New-Item -ItemType Directory -Force -Path $CacheDir | Out-Null
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

function Invoke-DownloadWithRetry {
    param(
        [string]$Url,
        [string]$Destination
    )

    $TmpPath = "$Destination.tmp.$PID"
    for ($Attempt = 1; $Attempt -le 4; $Attempt++) {
        try {
            if (Test-Path $TmpPath) {
                Remove-Item -Force $TmpPath
            }
            $PrevProgress = $ProgressPreference
            $ProgressPreference = "SilentlyContinue"
            try {
                Invoke-WebRequest -Uri $Url -OutFile $TmpPath -UseBasicParsing -MaximumRedirection 10
            } finally {
                $ProgressPreference = $PrevProgress
            }
            Move-Item -Force $TmpPath $Destination
            return
        } catch {
            if (Test-Path $TmpPath) {
                Remove-Item -Force $TmpPath -ErrorAction SilentlyContinue
            }
            if ($Attempt -eq 4) {
                throw "Failed downloading $Url after 4 attempts: $_"
            }
            Start-Sleep -Seconds (2 * $Attempt)
        }
    }
}

function Expand-GzipFile {
    param(
        [string]$SourceGz,
        [string]$Destination
    )

    $TmpOut = "$Destination.extract.$PID"
    if (Test-Path $TmpOut) {
        Remove-Item -Force $TmpOut
    }

    $InStream = [System.IO.File]::OpenRead($SourceGz)
    try {
        $GzipStream = New-Object System.IO.Compression.GZipStream($InStream, [System.IO.Compression.CompressionMode]::Decompress)
        try {
            $OutStream = [System.IO.File]::Create($TmpOut)
            try {
                $GzipStream.CopyTo($OutStream)
            } finally {
                $OutStream.Dispose()
            }
        } finally {
            $GzipStream.Dispose()
        }
    } finally {
        $InStream.Dispose()
    }

    Move-Item -Force $TmpOut $Destination
}

function Ensure-CachedGzBinary {
    param(
        [string]$Name,
        [string]$Url
    )

    $Cached = Join-Path $CacheDir $Name
    if ((Test-Path $Cached) -and ((Get-Item $Cached).Length -ge $MinBinaryBytes)) {
        return
    }

    Write-Host "    Fetching $Name (win32-x64, ffmpeg-static $FfmpegStaticTag)..."
    $GzPath = "$Cached.gz"
    Invoke-DownloadWithRetry -Url $Url -Destination $GzPath
    try {
        Expand-GzipFile -SourceGz $GzPath -Destination $Cached
    } finally {
        if (Test-Path $GzPath) {
            Remove-Item -Force $GzPath -ErrorAction SilentlyContinue
        }
    }

    $Size = (Get-Item $Cached).Length
    if ($Size -lt $MinBinaryBytes) {
        Remove-Item -Force $Cached -ErrorAction SilentlyContinue
        throw "Downloaded $Name is unexpectedly small ($Size bytes < $MinBinaryBytes)."
    }
}

function Ensure-CachedRawBinary {
    param(
        [string]$Name,
        [string]$Url
    )

    $Cached = Join-Path $CacheDir $Name
    if ((Test-Path $Cached) -and ((Get-Item $Cached).Length -ge $MinBinaryBytes)) {
        return
    }

    Write-Host "    Fetching $Name (yt-dlp latest)..."
    Invoke-DownloadWithRetry -Url $Url -Destination $Cached

    $Size = (Get-Item $Cached).Length
    if ($Size -lt $MinBinaryBytes) {
        Remove-Item -Force $Cached -ErrorAction SilentlyContinue
        throw "Downloaded $Name is unexpectedly small ($Size bytes < $MinBinaryBytes)."
    }
}

function Ensure-CachedLicense {
    param(
        [string]$Url
    )

    $Cached = Join-Path $CacheDir "FFMPEG-LICENSE.txt"
    if ((Test-Path $Cached) -and ((Get-Item $Cached).Length -gt 0)) {
        return
    }

    Write-Host "    Fetching FFMPEG-LICENSE.txt (win32-x64)..."
    Invoke-DownloadWithRetry -Url $Url -Destination $Cached
    if (-not (Test-Path $Cached) -or ((Get-Item $Cached).Length -eq 0)) {
        throw "Downloaded FFMPEG-LICENSE.txt is empty."
    }
}

Write-Host "==> Staging bundled runtime media tools for $TargetTriple into $OutDir..."
Ensure-CachedGzBinary -Name "ffmpeg.exe" -Url "$FfmpegBaseUrl/ffmpeg-win32-x64.gz"
Ensure-CachedGzBinary -Name "ffprobe.exe" -Url "$FfmpegBaseUrl/ffprobe-win32-x64.gz"
Ensure-CachedRawBinary -Name "yt-dlp.exe" -Url "$YtDlpBaseUrl/yt-dlp.exe"
Ensure-CachedLicense -Url "$FfmpegBaseUrl/win32-x64.LICENSE"

foreach ($Tool in @("ffmpeg.exe", "ffprobe.exe", "yt-dlp.exe")) {
    $Src = Join-Path $CacheDir $Tool
    $Dst = Join-Path $OutDir $Tool
    Copy-Item -Force $Src $Dst
    $Len = (Get-Item $Dst).Length
    if ($Len -lt $MinBinaryBytes) {
        throw "Staged $Tool is unexpectedly small ($Len bytes)."
    }
    Write-Host ("    {0} ({1:N2} MiB)" -f $Tool, ($Len / 1MB))
}

Copy-Item -Force (Join-Path $CacheDir "FFMPEG-LICENSE.txt") (Join-Path $OutDir "FFMPEG-LICENSE.txt")
