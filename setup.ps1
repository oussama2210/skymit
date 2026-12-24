# Builds skymitt on this computer and connects it to Claude Code and Codex.
#
#   powershell -ExecutionPolicy Bypass -File setup.ps1
#
# Needs no administrator rights and changes no Windows settings. Everything goes
# into the folder .dev next to this file, so deleting the project removes it. Only
# the entry in the Start menu is outside of it.
param(
    # Only build. Do not add skymitt to Claude Code and Codex.
    [switch]$NoConnect,
    # Do not add Skymitt to the Start menu.
    [switch]$NoShortcut
)
$ErrorActionPreference = 'Stop'
# Windows PowerShell downloads many times slower while it shows progress.
$ProgressPreference = 'SilentlyContinue'
Set-Location $PSScriptRoot
. .\dev.ps1

function Write-Step($Text) { Write-Host "`n== $Text" }

function Stop-Setup($Text) {
    Write-Host "`nSETUP FAILED: $Text"
    exit 1
}

# Windows on ARM would need its own build, which nobody has tried.
if ([Environment]::OSVersion.Version.Build -lt 19041) { Stop-Setup 'Windows 10 version 2004 or newer is needed.' }
if ($env:PROCESSOR_ARCHITECTURE -ne 'AMD64') { Stop-Setup 'a 64-bit Intel or AMD computer is needed.' }

if (Test-Path "$dev\cargo\bin\cargo.exe") {
    Write-Step 'Rust is already here'
} else {
    $free = (Get-Item $PSScriptRoot).PSDrive.Free
    if ($free -lt 3GB) { Stop-Setup "about 2 GB are needed, and only $([math]::Round($free / 1GB, 1)) GB are free on this drive." }
    Write-Step "Installing Rust into $dev (about 700 MB)"
    New-Item -ItemType Directory -Force "$dev\downloads" | Out-Null
    $installer = "$dev\downloads\rustup-init.exe"
    $source = 'https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe'
    [Net.ServicePointManager]::SecurityProtocol = 'Tls12'
    if (-not (Test-Path $installer)) { Invoke-WebRequest -UseBasicParsing $source -OutFile $installer }
    $sum = [Text.Encoding]::ASCII.GetString((Invoke-WebRequest -UseBasicParsing "$source.sha256").Content).Substring(0, 64)
    if ((Get-FileHash $installer -Algorithm SHA256).Hash -ne $sum) {
        Remove-Item $installer
        Stop-Setup 'the Rust installer is damaged. Run this again.'
    }
    # Another Rust on this computer does not matter.
    $env:RUSTUP_INIT_SKIP_PATH_CHECK = 'yes'
    # This toolchain brings its own linker, so no Visual Studio is needed.
    & $installer -y --no-modify-path --profile minimal --default-toolchain none --default-host x86_64-pc-windows-gnullvm
    if ($LASTEXITCODE) { Stop-Setup 'Rust could not be installed.' }
}

Write-Step 'Building skymitt (some minutes the first time)'
& "$dev\cargo\bin\cargo.exe" build --release --locked -p skymitt-app
if ($LASTEXITCODE) { Stop-Setup 'the program could not be built. The reason is above.' }

# An open AI program may still use the old one. It cannot be deleted then, but
# it can be renamed.
$program = "$dev\bin\skymitt.exe"
New-Item -ItemType Directory -Force "$dev\bin" | Out-Null
Get-ChildItem "$dev\bin\skymitt-old-*.exe" | Remove-Item -ErrorAction SilentlyContinue
if (Test-Path $program) { Move-Item $program "$dev\bin\skymitt-old-$(Get-Date -Format yyyyMMddHHmmss).exe" }
Copy-Item "$env:CARGO_TARGET_DIR\release\skymitt.exe" $program
& $program --version
if ($LASTEXITCODE) { Stop-Setup 'the program was built but does not start.' }

if (-not $NoShortcut) {
    Write-Step 'Adding Skymitt to the Start menu'
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut("$([Environment]::GetFolderPath('Programs'))\Skymitt.lnk")
    $link.TargetPath = $program
    $link.Description = 'Tell your computer what to do'
    $link.Save()
}

$connected = @()
if (-not $NoConnect) {
    # '--' needs the quotes. PowerShell swallows it otherwise.
    if (Get-Command claude -ErrorAction SilentlyContinue) {
        Write-Step 'Connecting Claude Code'
        # Fails if it was never added, which is fine. An old entry can point to
        # another folder.
        $ErrorActionPreference = 'Continue'
        claude mcp remove --scope user skymitt 2>$null | Out-Null
        claude mcp add --scope user skymitt '--' $program mcp
        if ($LASTEXITCODE -eq 0) { $connected += 'Claude Code' }
        $ErrorActionPreference = 'Stop'
    }
    if (Get-Command codex -ErrorAction SilentlyContinue) {
        Write-Step 'Connecting Codex'
        $ErrorActionPreference = 'Continue'
        codex mcp add skymitt '--' $program mcp
        if ($LASTEXITCODE -eq 0) { $connected += 'Codex' }
        $ErrorActionPreference = 'Stop'
    }
}

Write-Step 'Done'
Write-Host "Program:   $program"
if (-not $NoShortcut) { Write-Host 'Window:    open Skymitt from the Start menu to talk to it without an AI program.' }
Write-Host 'Clipboard: skymitt uses it to write text and gives it back at once. Something special you copied may be lost.'
if ($connected) {
    Write-Host "Connected: $($connected -join ', '). Restart it, and skymitt is there."
} else {
    Write-Host 'Connected: nothing. Add this local (stdio) MCP server to your AI program:'
    Write-Host '  name:      skymitt'
    Write-Host "  command:   $program"
    Write-Host '  arguments: mcp'
}
