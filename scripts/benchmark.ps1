param(
    [int]$Threads = 4,
    [int]$HashMB = 64,
    [int]$Repetitions = 3,
    [string]$OutputPath = "benchmarks/latest_benchmark.json"
)

$ErrorActionPreference = "Stop"

function Invoke-BenchmarkRun {
    param(
        [string]$EnginePath,
        [int]$Threads,
        [int]$HashMB
    )

    $commands = @(
        "uci",
        "setoption name Threads value $Threads",
        "setoption name Hash value $HashMB",
        "isready",
        "bench",
        "bench scaling",
        "bench buckets",
        "quit"
    ) -join "`n"

    $rawOutput = $commands | & $EnginePath
    $infoLines = $rawOutput | Where-Object { $_ -like "info string *" }

    $bucket2 = $null
    $bucket4 = $null
    foreach ($line in $infoLines) {
        if ($line -match 'TT buckets=2: .* \((\d+) nps(?:,|\))') {
            $bucket2 = [int64]$Matches[1]
        }
        elseif ($line -match 'TT buckets=4: .* \((\d+) nps(?:,|\))') {
            $bucket4 = [int64]$Matches[1]
        }
    }

    [pscustomobject]@{
        lines = $infoLines
        bucket_2way_nps = $bucket2
        bucket_4way_nps = $bucket4
    }
}

$repoRoot = Split-Path -Parent $PSScriptRoot
$enginePath = Join-Path $repoRoot "target\release\opus_chess.exe"
$outputFullPath = Join-Path $repoRoot $OutputPath
$outputDir = Split-Path -Parent $outputFullPath

if (-not (Test-Path $outputDir)) {
    New-Item -ItemType Directory -Path $outputDir | Out-Null
}

Push-Location $repoRoot
try {
    cargo build --release | Out-Host

    $runs = @()
    for ($i = 1; $i -le $Repetitions; $i++) {
        $run = Invoke-BenchmarkRun -EnginePath $enginePath -Threads $Threads -HashMB $HashMB
        $runs += [pscustomobject]@{
            run = $i
            lines = $run.lines
            bucket_2way_nps = $run.bucket_2way_nps
            bucket_4way_nps = $run.bucket_4way_nps
        }
    }
}
finally {
    Pop-Location
}

$twoWaySamples = @($runs | Where-Object { $_.bucket_2way_nps -ne $null } | ForEach-Object { $_.bucket_2way_nps })
$fourWaySamples = @($runs | Where-Object { $_.bucket_4way_nps -ne $null } | ForEach-Object { $_.bucket_4way_nps })
$twoWayAverage = if ($twoWaySamples.Count -gt 0) { [int64](($twoWaySamples | Measure-Object -Average).Average) } else { $null }
$fourWayAverage = if ($fourWaySamples.Count -gt 0) { [int64](($fourWaySamples | Measure-Object -Average).Average) } else { $null }
$recommendedBucket = if ($null -ne $twoWayAverage -and $null -ne $fourWayAverage) {
    if ($fourWayAverage -gt $twoWayAverage) { 4 } else { 2 }
} else {
    $null
}

$result = [ordered]@{
    generated_at = (Get-Date).ToString("s")
    machine = $env:COMPUTERNAME
    threads = $Threads
    hash_mb = $HashMB
    repetitions = $Repetitions
    engine = "opus_chess"
    summary = [ordered]@{
        bucket_2way_avg_nps = $twoWayAverage
        bucket_4way_avg_nps = $fourWayAverage
        recommended_bucket = $recommendedBucket
    }
    runs = $runs
}

$result | ConvertTo-Json -Depth 6 | Set-Content -Path $outputFullPath
$runs | ForEach-Object { $_.lines } | Set-Content -Path ($outputFullPath -replace "\.json$", ".log")

Write-Host "Saved benchmark report to $outputFullPath"
