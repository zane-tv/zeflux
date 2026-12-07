param(
    [string]$TargetTriple = "x86_64-pc-windows-msvc",
    [Parameter(Mandatory = $true)]
    [string]$OutDir,
    [string]$CacheRoot = "",
    [switch]$IncludeYtDlp
)

$ErrorActionPreference = "Stop"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$WantYtDlp = $IncludeYtDlp.IsPresent -or ($env:INCLUDE_YTDLP -eq "1")

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoRoot = Split-Path -Parent $ScriptDir

if ($TargetTriple -ne "x86_64-pc-windows-msvc") {
    throw "Unsupported target triple '$TargetTriple' for Windows runtime tool fetcher."
}

$FfmpegStaticTag = "b6.1.1"
$FfmpegBaseUrl = "https://github.com/eugeneware/ffmpeg-static/releases/download/$FfmpegStaticTag"
$YtDlpBaseUrl = "https://github.com/yt-dlp/yt-dlp/releases/latest/download"
$MinFfmpegBytes = 1048576
$MinYtDlpBinBytes = 65536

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
    if ((Test-Path $Cached) -and ((Get-Item $Cached).Length -ge $MinFfmpegBytes)) {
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
    if ($Size -lt $MinFfmpegBytes) {
        Remove-Item -Force $Cached -ErrorAction SilentlyContinue
        throw "Downloaded $Name is unexpectedly small ($Size bytes < $MinFfmpegBytes)."
    }
}

function Ensure-CachedYtDlpOnedir {
    param(
        [string]$Url
    )

    $OneDir = Join-Path $CacheDir "yt-dlp-onedir"
    $CachedExe = Join-Path $OneDir "yt-dlp.exe"
    $CachedInternal = Join-Path $OneDir "_internal"
    if ((Test-Path $CachedExe) -and (Test-Path $CachedInternal) -and ((Get-Item $CachedExe).Length -ge $MinYtDlpBinBytes)) {
        return
    }

    Write-Host "    Fetching yt-dlp onedir (yt-dlp_win.zip, fast boot)..."
    $ZipPath = Join-Path $CacheDir "yt-dlp_win.zip.tmp.$PID"
    $ExtractTmp = Join-Path $CacheDir "yt-dlp-onedir.tmp.$PID"
    if (Test-Path $ExtractTmp) {
        Remove-Item -Recurse -Force $ExtractTmp
    }
    New-Item -ItemType Directory -Force -Path $ExtractTmp | Out-Null

    Invoke-DownloadWithRetry -Url $Url -Destination $ZipPath
    try {
        $PrevProgress = $ProgressPreference
        $ProgressPreference = "SilentlyContinue"
        try {
            Expand-Archive -Path $ZipPath -DestinationPath $ExtractTmp -Force
        } finally {
            $ProgressPreference = $PrevProgress
        }
    } finally {
        if (Test-Path $ZipPath) {
            Remove-Item -Force $ZipPath -ErrorAction SilentlyContinue
        }
    }

    $ExtractedExe = Join-Path $ExtractTmp "yt-dlp.exe"
    $ExtractedInternal = Join-Path $ExtractTmp "_internal"
    if (-not (Test-Path $ExtractedExe) -or -not (Test-Path $ExtractedInternal)) {
        Remove-Item -Recurse -Force $ExtractTmp -ErrorAction SilentlyContinue
        throw "Extracted yt-dlp_win.zip missing yt-dlp.exe or _internal\."
    }

    $Size = (Get-Item $ExtractedExe).Length
    if ($Size -lt $MinYtDlpBinBytes) {
        Remove-Item -Recurse -Force $ExtractTmp -ErrorAction SilentlyContinue
        throw "Extracted yt-dlp.exe is unexpectedly small ($Size bytes < $MinYtDlpBinBytes)."
    }

    if (Test-Path $OneDir) {
        Remove-Item -Recurse -Force $OneDir
    }
    Move-Item -Force $ExtractTmp $OneDir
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

Write-Host "==> Staging bundled runtime media tools for $TargetTriple into $OutDir (IncludeYtDlp=$WantYtDlp)..."
Ensure-CachedGzBinary -Name "ffmpeg.exe" -Url "$FfmpegBaseUrl/ffmpeg-win32-x64.gz"
Ensure-CachedGzBinary -Name "ffprobe.exe" -Url "$FfmpegBaseUrl/ffprobe-win32-x64.gz"
Ensure-CachedLicense -Url "$FfmpegBaseUrl/win32-x64.LICENSE"
if ($WantYtDlp) {
    Ensure-CachedYtDlpOnedir -Url "$YtDlpBaseUrl/yt-dlp_win.zip"
}

foreach ($Tool in @("ffmpeg.exe", "ffprobe.exe")) {
    $Src = Join-Path $CacheDir $Tool
    $Dst = Join-Path $OutDir $Tool
    Copy-Item -Force $Src $Dst
    $Len = (Get-Item $Dst).Length
    if ($Len -lt $MinFfmpegBytes) {
        throw "Staged $Tool is unexpectedly small ($Len bytes)."
    }
    Write-Host ("    {0} ({1:N2} MiB)" -f $Tool, ($Len / 1MB))
}

$YtDlpDst = Join-Path $OutDir "yt-dlp.exe"
$InternalDst = Join-Path $OutDir "_internal"
if ($WantYtDlp) {
    $OneDirSrc = Join-Path $CacheDir "yt-dlp-onedir"
    Copy-Item -Force (Join-Path $OneDirSrc "yt-dlp.exe") $YtDlpDst
    if (Test-Path $InternalDst) {
        Remove-Item -Recurse -Force $InternalDst
    }
    Copy-Item -Recurse -Force (Join-Path $OneDirSrc "_internal") $InternalDst

    if (-not (Test-Path $YtDlpDst) -or -not (Test-Path $InternalDst)) {
        throw "Staged yt-dlp onedir incomplete in $OutDir."
    }
    $YtLen = (Get-Item $YtDlpDst).Length
    Write-Host ("    yt-dlp.exe ({0:N2} MiB) + _internal\" -f ($YtLen / 1MB))
} else {
    if (Test-Path $YtDlpDst) {
        Remove-Item -Force $YtDlpDst
    }
    if (Test-Path $InternalDst) {
        Remove-Item -Recurse -Force $InternalDst
    }
}

Copy-Item -Force (Join-Path $CacheDir "FFMPEG-LICENSE.txt") (Join-Path $OutDir "FFMPEG-LICENSE.txt")
