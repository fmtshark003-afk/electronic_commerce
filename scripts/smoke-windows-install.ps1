param([string]$BundleRoot = "src-tauri/target/release/bundle")
$ErrorActionPreference = "Stop"
if ($env:GITHUB_ACTIONS -ne "true" -or $env:RUNNER_ENVIRONMENT -ne "github-hosted") {
    throw "Installer smoke is restricted to disposable GitHub-hosted runners."
}
$startupCounter = Join-Path $PSScriptRoot "smoke_startup_events.py"

function Invoke-CheckedProcess {
    param([string]$FilePath, [string[]]$Arguments, [int[]]$AllowedExitCodes = @(0))
    $process = Start-Process -FilePath $FilePath -ArgumentList $Arguments -Wait -PassThru
    if ($AllowedExitCodes -notcontains $process.ExitCode) { throw "Process failed ($($process.ExitCode)): $FilePath $($Arguments -join ' ')" }
}
function Get-InstalledWorkbench {
    $roots = @(
        "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*",
        "HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*",
        "HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*"
    )
    foreach ($root in $roots) {
        foreach ($item in (Get-ChildItem -Path $root -ErrorAction SilentlyContinue)) {
            $entry = Get-ItemProperty -LiteralPath $item.PSPath -ErrorAction SilentlyContinue
            if ($entry.DisplayName -and ($entry.DisplayName -like "*电商工作台*" -or $entry.DisplayName -like "*Commerce Workbench*")) { return $entry }
        }
    }
    return $null
}
function Find-WorkbenchExecutable {
    param([string]$SearchRoot)
    if (-not (Test-Path -LiteralPath $SearchRoot)) { throw "Install directory does not exist: $SearchRoot" }
    $matches = @(Get-ChildItem -LiteralPath $SearchRoot -Filter "electronic-commerce-workbench.exe" -File -Recurse -ErrorAction SilentlyContinue)
    if ($matches.Count -ne 1) { throw "Expected exactly one application executable under $SearchRoot; found $($matches.Count)" }
    return $matches[0].FullName
}

$appDataDir = Join-Path $env:APPDATA "com.electroniccommerce.workbench"
$databasePath = Join-Path $appDataDir "database/workbench.sqlite"
$workspaceDir = Join-Path $appDataDir "workspace"
$sentinelPath = Join-Path $workspaceDir "g3-install-smoke-persistence.txt"
$sentinelValue = "G3-PERSISTENCE-CHECK-20261203"
if (Test-Path -LiteralPath $appDataDir) { throw "Unexpected existing application data; refusing deletion." }

function Get-StartupCount {
    $count = & python $startupCounter (Join-Path $appDataDir "logs") application_started
    if ($LASTEXITCODE -ne 0) { throw "Cannot validate startup log records" }
    return [int]$count
}
function Get-FrontendReadyCount {
    $count = & python $startupCounter (Join-Path $appDataDir "logs") frontend_ready
    if ($LASTEXITCODE -ne 0) { throw "Cannot validate frontend readiness log records" }
    return [int]$count
}

function Assert-FirstLaunchData {
    if (-not (Test-Path -LiteralPath $databasePath)) { throw "First launch did not create SQLite: $databasePath" }
    $bytes = [System.IO.File]::ReadAllBytes($databasePath)
    if ($bytes.Length -lt 100) { throw "SQLite database is unexpectedly small" }
    if ([System.Text.Encoding]::ASCII.GetString($bytes, 0, 15) -ne "SQLite format 3" -or $bytes[15] -ne 0) { throw "Invalid SQLite database header" }
    $pythonCode = 'import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); print(c.execute(''SELECT COALESCE(MAX(version),0) FROM schema_migrations'').fetchone()[0])'
    $schemaVersion = & python -c $pythonCode $databasePath
    if ($LASTEXITCODE -ne 0 -or [int]$schemaVersion -ne 7) {
        throw "Expected SQLite schema version 7; got '$schemaVersion'"
    }
    if (-not (Test-Path -LiteralPath $workspaceDir -PathType Container)) { throw "Default workspace was not created" }
    $logsDir = Join-Path $appDataDir "logs"
    $logs = @(Get-ChildItem -LiteralPath $logsDir -Filter "workbench-*.jsonl" -File -ErrorAction SilentlyContinue)
    if ($logs.Count -eq 0) { throw "Application log was not created" }
    if (-not (Select-String -Path $logs.FullName -Pattern '"event"\s*:\s*"application_started"' -Quiet)) { throw "Startup event missing from application log" }
}
function Start-And-CheckWorkbench {
    param([string]$Executable, [string]$Label)
    Write-Host "Launching $Label from $Executable"
    $runtimeRoot = Join-Path (Split-Path -Parent $Executable) "sidecars/social-auto-upload"
    & python (Join-Path $PSScriptRoot "verify_bundled_social_auto_upload_runtime.py") --runtime-root $runtimeRoot
    if ($LASTEXITCODE -ne 0) { throw "$Label bundled adapter runtime verification failed" }
    $baseline = Get-StartupCount
    $frontendBaseline = Get-FrontendReadyCount
    $ready = $false
    $diagnosticPath = Join-Path $env:RUNNER_TEMP ("workbench-startup-" + [guid]::NewGuid().ToString("N") + ".jsonl")
    $previousDiagnosticPath = $env:ELECTRONIC_COMMERCE_STARTUP_DIAGNOSTICS
    $env:ELECTRONIC_COMMERCE_STARTUP_DIAGNOSTICS = $diagnosticPath
    try {
        $process = Start-Process -FilePath $Executable -WorkingDirectory (Split-Path -Parent $Executable) -PassThru
    } finally {
        if ($null -eq $previousDiagnosticPath) {
            Remove-Item Env:ELECTRONIC_COMMERCE_STARTUP_DIAGNOSTICS -ErrorAction SilentlyContinue
        } else {
            $env:ELECTRONIC_COMMERCE_STARTUP_DIAGNOSTICS = $previousDiagnosticPath
        }
    }
    try {
        $deadline = (Get-Date).AddSeconds(30)
        while ((Get-Date) -lt $deadline) {
            if (-not (Get-Process -Id $process.Id -ErrorAction SilentlyContinue)) {
                throw "$Label exited during startup (PID $($process.Id), exit code $($process.ExitCode))"
            }
            if (Test-Path -LiteralPath $diagnosticPath) {
                $diagnosticRecords = @(Get-Content -LiteralPath $diagnosticPath | ForEach-Object { $_ | ConvertFrom-Json })
                $resolvedPath = $diagnosticRecords | Where-Object { $_.stage -eq "local_data_initialized" } | Select-Object -Last 1
                if ($resolvedPath -and -not [string]::IsNullOrWhiteSpace([string]$resolvedPath.detail)) {
                    $script:appDataDir = [string]$resolvedPath.detail
                    $script:databasePath = Join-Path $script:appDataDir "database/workbench.sqlite"
                    $script:workspaceDir = Join-Path $script:appDataDir "workspace"
                    $script:sentinelPath = Join-Path $script:workspaceDir "g3-install-smoke-persistence.txt"
                }
            }
            if ((Test-Path -LiteralPath $databasePath) -and ((Get-StartupCount) -gt $baseline) -and ((Get-FrontendReadyCount) -gt $frontendBaseline)) {
                if (Get-Process -Id $process.Id -ErrorAction SilentlyContinue) { $ready = $true; break }
            }
            Start-Sleep -Seconds 1
        }
        if (-not $ready) {
            $running = Get-Process -Id $process.Id -ErrorAction SilentlyContinue |
                Select-Object Id, ProcessName, Path, MainWindowHandle, StartTime
            Write-Host "Expected app-data directory: $appDataDir"
            Write-Host "APPDATA=$env:APPDATA; LOCALAPPDATA=$env:LOCALAPPDATA"
            Write-Host "Launched process metadata: $($running | ConvertTo-Json -Compress)"
            $discovered = @(
                Get-ChildItem -Path $env:APPDATA, $env:LOCALAPPDATA -Filter "workbench.sqlite" -File -Recurse -ErrorAction SilentlyContinue |
                Select-Object -First 5 -ExpandProperty FullName
            )
            Write-Host "Discovered SQLite candidates: $($discovered -join '; ')"
            if (Test-Path -LiteralPath $diagnosticPath) {
                Write-Host "Startup diagnostics:"
                Get-Content -LiteralPath $diagnosticPath | ForEach-Object { Write-Host $_ }
            } else {
                Write-Host "No startup diagnostic file was created; setup hook may not have run."
            }
            $recentEvents = @(
                Get-WinEvent -FilterHashtable @{ LogName = "Application"; StartTime = (Get-Date).AddMinutes(-3) } -ErrorAction SilentlyContinue |
                Where-Object { $_.ProviderName -match "Application Error|\.NET Runtime|Windows Error Reporting" } |
                Select-Object -First 10 TimeCreated, ProviderName, Id, LevelDisplayName, Message
            )
            if ($recentEvents.Count -gt 0) { Write-Host "Recent application events: $($recentEvents | ConvertTo-Json -Depth 4 -Compress)" }
            throw "$Label did not mount the packaged Vue frontend (frontend_ready IPC), initialize SQLite and emit a startup event within 30 seconds. A localhost refusal or missing asset now fails this release gate."
        }

        $diagnosticDeadline = (Get-Date).AddSeconds(5)
        $requiredStages = @("setup_started", "local_data_initialized", "application_started", "frontend_ready")
        $diagnosticRecords = @()
        $stageNames = @()
        do {
            try {
                $diagnosticRecords = @(Get-Content -LiteralPath $diagnosticPath | ForEach-Object { $_ | ConvertFrom-Json })
                $stageNames = @($diagnosticRecords | ForEach-Object { [string]$_.stage })
            } catch {
                $diagnosticRecords = @()
                $stageNames = @()
            }
            if (@($requiredStages | Where-Object { $stageNames -notcontains $_ }).Count -eq 0) { break }
            Start-Sleep -Milliseconds 100
        } while ((Get-Date) -lt $diagnosticDeadline)

        $missingStages = @($requiredStages | Where-Object { $stageNames -notcontains $_ })
        if ($missingStages.Count -gt 0) {
            throw "$Label startup diagnostics are incomplete; missing stages: $($missingStages -join ', ')"
        }
        $resolvedPathRecord = $diagnosticRecords |
            Where-Object { $_.stage -eq "local_data_initialized" -and -not [string]::IsNullOrWhiteSpace([string]$_.detail) } |
            Select-Object -Last 1
        if (-not $resolvedPathRecord) { throw "$Label did not report its resolved app-data directory" }
        $resolvedAppDataDir = [System.IO.Path]::GetFullPath([string]$resolvedPathRecord.detail)
        $expectedAppDataDir = [System.IO.Path]::GetFullPath([string]$appDataDir)
        if (-not [string]::Equals($resolvedAppDataDir, $expectedAppDataDir, [System.StringComparison]::OrdinalIgnoreCase)) {
            throw "$Label app-data directory changed after startup validation"
        }
        Write-Host "Resolved app-data directory: $resolvedAppDataDir"
        Write-Host "Startup diagnostic stages: $($stageNames -join ', ')"
    } finally {
    if (Get-Process -Id $process.Id -ErrorAction SilentlyContinue) {
        Stop-Process -Id $process.Id -Force
    }
    if (-not $process.WaitForExit(10000)) {
        throw "$Label did not exit after the smoke-test stop request"
    }
    }
    if ((Get-StartupCount) -le $baseline) { throw "Fresh startup event missing from log" }
    if ((Get-FrontendReadyCount) -le $frontendBaseline) { throw "Packaged frontend did not report readiness through Tauri IPC" }
    # Windows may deny raw reads while the app still owns SQLite's file handle.
    # Close the process first, then validate the on-disk database and logs.
    Assert-FirstLaunchData
}

$msiFiles = @(Get-ChildItem -LiteralPath (Join-Path $BundleRoot "msi") -Filter "*.msi" -File)
$nsisFiles = @(Get-ChildItem -LiteralPath (Join-Path $BundleRoot "nsis") -Filter "*.exe" -File)
if ($msiFiles.Count -ne 1 -or $nsisFiles.Count -ne 1) { throw "Expected exactly one MSI and one NSIS installer" }

$msiLog = Join-Path $env:RUNNER_TEMP "electronic-commerce-msi-install.log"
$msiArgs = '/i "' + $msiFiles[0].FullName + '" /qn /norestart /L*v "' + $msiLog + '"'
Invoke-CheckedProcess -FilePath "msiexec.exe" -Arguments @($msiArgs) -AllowedExitCodes @(0, 3010)

$product = Get-InstalledWorkbench
if (-not $product) { throw "MSI uninstall registry entry for 电商工作台 was not found" }
$msiInstallRoot = [string]$product.InstallLocation
if ([string]::IsNullOrWhiteSpace($msiInstallRoot) -and $product.DisplayIcon) {
    $iconPath = ([string]$product.DisplayIcon -replace ",\d+$", "").Trim('"')
    if (Test-Path -LiteralPath $iconPath) { $msiInstallRoot = Split-Path -Parent $iconPath }
}
if ([string]::IsNullOrWhiteSpace($msiInstallRoot)) { throw "MSI registry entry has no usable install location" }

$msiExecutable = Find-WorkbenchExecutable -SearchRoot $msiInstallRoot
Start-And-CheckWorkbench -Executable $msiExecutable -Label "MSI-installed application"
Set-Content -LiteralPath $sentinelPath -Value $sentinelValue -NoNewline -Encoding utf8

$guidMatch = [regex]::Match([string]$product.UninstallString, "\{[0-9A-Fa-f-]{36}\}")
if (-not $guidMatch.Success) { throw "Could not identify MSI product code for uninstall" }
Invoke-CheckedProcess -FilePath "msiexec.exe" -Arguments @("/x", $guidMatch.Value, "/qn", "/norestart") -AllowedExitCodes @(0, 3010)
Start-Sleep -Seconds 2
if (Test-Path -LiteralPath $msiExecutable) { throw "MSI uninstall left application executable behind" }
if (-not (Test-Path -LiteralPath $sentinelPath) -or (Get-Content -LiteralPath $sentinelPath -Raw) -ne $sentinelValue) { throw "MSI uninstall removed user data" }
if (Get-InstalledWorkbench) { throw "MSI product remains registered after uninstall" }

$nsisInstallRoot = Join-Path $env:RUNNER_TEMP "electronic-commerce-nsis-smoke"
if (Test-Path -LiteralPath $nsisInstallRoot) { throw "Unexpected existing NSIS smoke directory; refusing deletion." }
Invoke-CheckedProcess -FilePath $nsisFiles[0].FullName -Arguments @("/S", "/D=$nsisInstallRoot")
$nsisExecutable = Find-WorkbenchExecutable -SearchRoot $nsisInstallRoot
Start-And-CheckWorkbench -Executable $nsisExecutable -Label "NSIS-installed application"
if (-not (Test-Path -LiteralPath $sentinelPath) -or (Get-Content -LiteralPath $sentinelPath -Raw) -ne $sentinelValue) { throw "NSIS install did not preserve existing user data" }

$uninstallers = @(Get-ChildItem -LiteralPath $nsisInstallRoot -File -Recurse | Where-Object { $_.Name -match "^(uninstall|unins).*\.exe$" })
if ($uninstallers.Count -ne 1) { throw "Expected exactly one NSIS uninstaller; found $($uninstallers.Count)" }
Invoke-CheckedProcess -FilePath $uninstallers[0].FullName -Arguments @("/S")
Start-Sleep -Seconds 2
if (Test-Path -LiteralPath $nsisExecutable) { throw "NSIS uninstall left application executable behind" }
if (-not (Test-Path -LiteralPath $sentinelPath) -or (Get-Content -LiteralPath $sentinelPath -Raw) -ne $sentinelValue) { throw "NSIS uninstall removed user data" }
Write-Host "PASS: MSI and NSIS install/launch/uninstall, SQLite initialization and user-data retention."
