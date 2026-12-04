param(
    [string]$EngineA = "target/release/opus_chess.exe",
    [string]$EngineB = "target/release/opus_chess.exe",
    [string[]]$EngineAOption = @(),
    [string[]]$EngineBOption = @(),
    [int]$Games = 4,
    [int]$MoveTimeMs = 50,
    [Nullable[int]]$Depth = $null,
    [int]$DepthBestMoveTimeoutMs = 30000,
    [int]$MaxPlies = 200,
    [string]$OpeningSuite = "",
    [switch]$PairedColors,
    [switch]$ClearHashEachMove,
    [switch]$ClearEngineAHashEachMove,
    [switch]$ClearEngineBHashEachMove,
    [string]$OutputPath = "selfplay/latest_selfplay.json"
)

$ErrorActionPreference = "Stop"

function Start-UciEngine {
    param(
        [string]$Path,
        [string]$Name
    )

    $processInfo = New-Object System.Diagnostics.ProcessStartInfo
    $processInfo.FileName = $Path
    $processInfo.RedirectStandardInput = $true
    $processInfo.RedirectStandardOutput = $true
    $processInfo.UseShellExecute = $false
    $processInfo.CreateNoWindow = $true

    $process = New-Object System.Diagnostics.Process
    $process.StartInfo = $processInfo
    $null = $process.Start()

    [pscustomobject]@{
        Name = $Name
        Process = $process
        Input = $process.StandardInput
        Output = $process.StandardOutput
    }
}

function Read-UciLine {
    param(
        $Engine,
        [int]$TimeoutMs = 5000
    )

    $task = $Engine.Output.ReadLineAsync()
    if (-not $task.Wait($TimeoutMs)) {
        throw "Timed out waiting for output from $($Engine.Name)"
    }

    $task.Result
}

function Read-UciUntil {
    param(
        $Engine,
        [scriptblock]$Predicate,
        [int]$TimeoutMs = 5000
    )

    $deadline = [System.Diagnostics.Stopwatch]::StartNew()
    while ($deadline.ElapsedMilliseconds -lt $TimeoutMs) {
        $remaining = [Math]::Max(50, $TimeoutMs - [int]$deadline.ElapsedMilliseconds)
        $line = Read-UciLine -Engine $Engine -TimeoutMs $remaining
        if (& $Predicate $line) {
            return $line
        }
    }

    throw "Timed out waiting for expected output from $($Engine.Name)"
}

function Send-Uci {
    param(
        $Engine,
        [string]$Command
    )

    $Engine.Input.WriteLine($Command)
    $Engine.Input.Flush()
}

function Initialize-UciEngine {
    param(
        $Engine,
        [string[]]$Options = @()
    )

    Send-Uci $Engine "uci"
    $null = Read-UciUntil $Engine { param($line) $line -eq "uciok" } 5000
    foreach ($option in $Options) {
        Send-Uci $Engine "setoption name $option"
    }
    Send-Uci $Engine "isready"
    $null = Read-UciUntil $Engine { param($line) $line -eq "readyok" } 5000
}

function Get-BestMove {
    param(
        $Engine,
        [string[]]$Moves,
        [int]$MoveTimeMs,
        [Nullable[int]]$Depth,
        [int]$DepthBestMoveTimeoutMs,
        [switch]$ClearHashBeforeSearch
    )

    if ($ClearHashBeforeSearch) {
        Send-Uci $Engine "setoption name Clear Hash"
        Send-Uci $Engine "isready"
        $null = Read-UciUntil $Engine { param($line) $line -eq "readyok" } 5000
    }

    $position = if ($Moves.Count -gt 0) {
        "position startpos moves $($Moves -join ' ')"
    } else {
        "position startpos"
    }

    $stopwatch = [System.Diagnostics.Stopwatch]::StartNew()
    Send-Uci $Engine $position
    if ($null -ne $Depth) {
        Send-Uci $Engine "go depth $Depth"
    } else {
        Send-Uci $Engine "go movetime $MoveTimeMs"
    }

    $bestMoveTimeoutMs = if ($null -ne $Depth) { $DepthBestMoveTimeoutMs } else { 10000 }
    $deadline = [System.Diagnostics.Stopwatch]::StartNew()
    $line = ""
    $finalInfo = ""
    while ($deadline.ElapsedMilliseconds -lt $bestMoveTimeoutMs) {
        $remaining = [Math]::Max(50, $bestMoveTimeoutMs - [int]$deadline.ElapsedMilliseconds)
        $output = Read-UciLine -Engine $Engine -TimeoutMs $remaining
        if ($output -like "info depth *") {
            $finalInfo = $output
            continue
        }
        if ($output.StartsWith("bestmove ")) {
            $line = $output
            break
        }
    }
    if ([string]::IsNullOrWhiteSpace($line)) {
        throw "Timed out waiting for bestmove from $($Engine.Name)"
    }
    $stopwatch.Stop()

    [pscustomobject]@{
        Move = ($line -split '\s+')[1]
        ElapsedMs = [int]$stopwatch.ElapsedMilliseconds
        FinalInfo = $finalInfo
        BestMoveLine = $line
    }
}

function Get-TerminalState {
    param(
        $Referee,
        [string[]]$Moves
    )

    $position = if ($Moves.Count -gt 0) {
        "position startpos moves $($Moves -join ' ')"
    } else {
        "position startpos"
    }

    Send-Uci $Referee $position
    Send-Uci $Referee "d"

    $inCheck = $false
    $legalMoves = $null
    do {
        $line = Read-UciLine -Engine $Referee -TimeoutMs 5000
        if ($line -like "In check:*") {
            $inCheck = $line.EndsWith("true")
        } elseif ($line -like "Legal moves:*") {
            $legalMoves = [int](($line -split ':\s*')[1])
        }
    } while (-not $line.StartsWith("Moves:"))

    [pscustomobject]@{
        InCheck = $inCheck
        LegalMoves = $legalMoves
    }
}

function Stop-UciEngine {
    param($Engine)

    if (-not $Engine.Process.HasExited) {
        try {
            Send-Uci $Engine "quit"
            $Engine.Process.WaitForExit(2000) | Out-Null
        } catch {
        }

        if (-not $Engine.Process.HasExited) {
            $Engine.Process.Kill()
        }
    }
}

function Load-OpeningSuite {
    param(
        [string]$Path
    )

    if ([string]::IsNullOrWhiteSpace($Path)) {
        return @()
    }

    $fullPath = if ([System.IO.Path]::IsPathRooted($Path)) {
        $Path
    } else {
        Join-Path $repoRoot $Path
    }

    if (-not (Test-Path $fullPath)) {
        throw "Opening suite not found: $fullPath"
    }

    $openings = @(Get-Content -LiteralPath $fullPath -Raw | ConvertFrom-Json)
    if ($openings.Count -eq 0) {
        throw "Opening suite is empty: $fullPath"
    }

    foreach ($opening in $openings) {
        if ([string]::IsNullOrWhiteSpace($opening.name)) {
            throw "Opening suite entry is missing a name"
        }
        if ($null -eq $opening.moves) {
            throw "Opening suite entry '$($opening.name)' is missing moves"
        }
    }

    $openings
}

function Get-OpeningForGame {
    param(
        [object[]]$Openings,
        [int]$Game,
        [switch]$PairedColors
    )

    if ($Openings.Count -eq 0) {
        return [pscustomobject]@{
            name = "startpos"
            moves = @()
        }
    }

    $openingIndex = if ($PairedColors) {
        [int][Math]::Floor(($Game - 1) / 2)
    } else {
        $Game - 1
    }

    $Openings[$openingIndex % $Openings.Count]
}

$repoRoot = Split-Path -Parent $PSScriptRoot
$engineAPath = Join-Path $repoRoot $EngineA
$engineBPath = Join-Path $repoRoot $EngineB
$outputFullPath = Join-Path $repoRoot $OutputPath
$outputDir = Split-Path -Parent $outputFullPath
$openings = Load-OpeningSuite -Path $OpeningSuite

if (-not (Test-Path $outputDir)) {
    New-Item -ItemType Directory -Path $outputDir | Out-Null
}

$engineAProc = $null
$engineBProc = $null
$refereeProc = $null

try {
    $engineAProc = Start-UciEngine -Path $engineAPath -Name "EngineA"
    $engineBProc = Start-UciEngine -Path $engineBPath -Name "EngineB"
    $refereeProc = Start-UciEngine -Path $engineAPath -Name "Referee"

    Initialize-UciEngine $engineAProc $EngineAOption
    Initialize-UciEngine $engineBProc $EngineBOption
    Initialize-UciEngine $refereeProc

    $results = @()
    $scoreA = 0.0
    $scoreB = 0.0
    $engineStats = @{
        EngineA = [ordered]@{ move_count = 0; total_ms = 0; max_ms = 0 }
        EngineB = [ordered]@{ move_count = 0; total_ms = 0; max_ms = 0 }
    }

    for ($game = 1; $game -le $Games; $game++) {
        $moves = New-Object System.Collections.Generic.List[string]
        $opening = Get-OpeningForGame -Openings $openings -Game $game -PairedColors:$PairedColors
        foreach ($move in @($opening.moves)) {
            $moves.Add([string]$move)
        }
        $whiteEngine = if ($game % 2 -eq 1) { $engineAProc } else { $engineBProc }
        $blackEngine = if ($game % 2 -eq 1) { $engineBProc } else { $engineAProc }
        $result = "1/2-1/2"
        $termination = "max_plies"
        $moveLog = New-Object System.Collections.Generic.List[object]

        Send-Uci $engineAProc "ucinewgame"
        Send-Uci $engineBProc "ucinewgame"
        Send-Uci $refereeProc "ucinewgame"

        for ($ply = $moves.Count; $ply -lt $MaxPlies; $ply++) {
            $sideToMove = if ($ply % 2 -eq 0) { "white" } else { "black" }
            $engine = if ($sideToMove -eq "white") { $whiteEngine } else { $blackEngine }
            $clearHashBeforeSearch = $ClearHashEachMove `
                -or ($engine.Name -eq "EngineA" -and $ClearEngineAHashEachMove) `
                -or ($engine.Name -eq "EngineB" -and $ClearEngineBHashEachMove)
            $searchResult = Get-BestMove `
                -Engine $engine `
                -Moves $moves.ToArray() `
                -MoveTimeMs $MoveTimeMs `
                -Depth $Depth `
                -DepthBestMoveTimeoutMs $DepthBestMoveTimeoutMs `
                -ClearHashBeforeSearch:$clearHashBeforeSearch
            $bestMove = $searchResult.Move
            $engineStats[$engine.Name].move_count += 1
            $engineStats[$engine.Name].total_ms += $searchResult.ElapsedMs
            $engineStats[$engine.Name].max_ms = [Math]::Max($engineStats[$engine.Name].max_ms, $searchResult.ElapsedMs)
            $moveLog.Add([pscustomobject]@{
                ply = $ply
                side = $sideToMove
                engine = $engine.Name
                move = $bestMove
                elapsed_ms = $searchResult.ElapsedMs
                final_info = $searchResult.FinalInfo
                bestmove_line = $searchResult.BestMoveLine
            })

            if ($bestMove -eq "0000") {
                $state = Get-TerminalState -Referee $refereeProc -Moves $moves.ToArray()
                if ($state.LegalMoves -eq 0 -and $state.InCheck) {
                    if ($sideToMove -eq "white") {
                        $result = "0-1"
                    } else {
                        $result = "1-0"
                    }
                    $termination = "checkmate"
                } else {
                    $result = "1/2-1/2"
                    $termination = "draw"
                }
                break
            }

            $moves.Add($bestMove)
        }

        switch ($result) {
            "1-0" {
                if ($whiteEngine -eq $engineAProc) { $scoreA += 1.0 } else { $scoreB += 1.0 }
            }
            "0-1" {
                if ($blackEngine -eq $engineAProc) { $scoreA += 1.0 } else { $scoreB += 1.0 }
            }
            default {
                $scoreA += 0.5
                $scoreB += 0.5
            }
        }

        $results += [pscustomobject]@{
            game = $game
            opening = $opening.name
            opening_moves = @($opening.moves)
            white = $whiteEngine.Name
            black = $blackEngine.Name
            result = $result
            termination = $termination
            plies = $moves.Count
            moves = $moves.ToArray()
            move_log = $moveLog.ToArray()
        }
    }

    $summary = [ordered]@{
        generated_at = (Get-Date).ToString("s")
        engine_a = $engineAPath
        engine_b = $engineBPath
        engine_a_options = $EngineAOption
        engine_b_options = $EngineBOption
        games = $Games
        movetime_ms = $MoveTimeMs
        depth = $Depth
        depth_bestmove_timeout_ms = $DepthBestMoveTimeoutMs
        max_plies = $MaxPlies
        paired_colors = [bool]$PairedColors
        clear_hash_each_move = [bool]$ClearHashEachMove
        clear_engine_a_hash_each_move = [bool]$ClearEngineAHashEachMove
        clear_engine_b_hash_each_move = [bool]$ClearEngineBHashEachMove
        opening_suite = $OpeningSuite
        opening_count = $openings.Count
        score_a = $scoreA
        score_b = $scoreB
        engine_a_avg_move_ms = if ($engineStats.EngineA.move_count -gt 0) {
            [Math]::Round($engineStats.EngineA.total_ms / $engineStats.EngineA.move_count, 2)
        } else {
            0
        }
        engine_b_avg_move_ms = if ($engineStats.EngineB.move_count -gt 0) {
            [Math]::Round($engineStats.EngineB.total_ms / $engineStats.EngineB.move_count, 2)
        } else {
            0
        }
        engine_a_max_move_ms = $engineStats.EngineA.max_ms
        engine_b_max_move_ms = $engineStats.EngineB.max_ms
        results = $results
    }

    $summary | ConvertTo-Json -Depth 6 | Set-Content -Path $outputFullPath
    Write-Host "Saved self-play report to $outputFullPath"
}
finally {
    if ($null -ne $engineAProc) { Stop-UciEngine $engineAProc }
    if ($null -ne $engineBProc) { Stop-UciEngine $engineBProc }
    if ($null -ne $refereeProc) { Stop-UciEngine $refereeProc }
}
