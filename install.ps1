# Installs the latest release of Skymitt for you. Run it again to update.
#
#   irm https://raw.githubusercontent.com/oussama2210/skymit/main/install.ps1 | iex
#
# Needs no administrator rights and changes no Windows settings. It downloads the
# program from GitHub, compares its SHA-256 with the one in the release, and adds
# Skymitt to the Start menu.
#
# $env:SKYMITT_FOLDER    another folder than %LOCALAPPDATA%\Programs\Skymitt
# $env:SKYMITT_NO_SHORTCUT = 1    no entry in the Start menu
& {
    $ErrorActionPreference = 'Stop'
    # Windows PowerShell downloads many times slower while it shows progress.
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = 'Tls12'

    if ([Environment]::OSVersion.Version.Build -lt 19041) { throw 'Skymitt needs Windows 10 version 2004 or newer.' }
    if (-not [Environment]::Is64BitOperatingSystem -or $env:PROCESSOR_ARCHITECTURE -eq 'ARM64') {
        throw 'Skymitt needs a 64-bit Intel or AMD computer.'
    }

    $release = 'https://github.com/oussama2210/skymit/releases/latest/download'
    $file = 'skymitt-windows-x64.zip'
    $folder = $env:SKYMITT_FOLDER
    if (-not $folder) { $folder = "$env:LOCALAPPDATA\Programs\Skymitt" }
    $program = Join-Path $folder 'skymitt.exe'
    $work = Join-Path ([IO.Path]::GetTempPath()) "skymitt-$([Guid]::NewGuid())"
    New-Item -ItemType Directory -Force $work, $folder | Out-Null

    try {
        Write-Host 'Downloading Skymitt ...'
        Invoke-WebRequest -UseBasicParsing "$release/$file" -OutFile "$work\$file"
        Invoke-WebRequest -UseBasicParsing "$release/SHA256SUMS" -OutFile "$work\SHA256SUMS"
        $line = Get-Content "$work\SHA256SUMS" | Where-Object { $_ -like "*$file" } | Select-Object -First 1
        if (-not $line -or (Get-FileHash "$work\$file" -Algorithm SHA256).Hash -ne $line.Substring(0, 64)) {
            throw 'The download is damaged. Run this again.'
        }
        Expand-Archive "$work\$file" "$work\new"

        # A program that is open cannot be replaced, but it can be renamed.
        Get-ChildItem $folder -Filter 'skymitt-old-*.exe' | Remove-Item -ErrorAction SilentlyContinue
        if (Test-Path $program) { Move-Item $program (Join-Path $folder "skymitt-old-$(Get-Date -Format yyyyMMddHHmmss).exe") }
        Copy-Item "$work\new\*" $folder -Force
    } finally {
        Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
    }

    if (-not $env:SKYMITT_NO_SHORTCUT) {
        $link = (New-Object -ComObject WScript.Shell).CreateShortcut("$([Environment]::GetFolderPath('Programs'))\Skymitt.lnk")
        $link.TargetPath = $program
        $link.Description = 'Tell your computer what to do'
        $link.Save()
    }

    Write-Host "Installed $(& $program --version) in $folder"
    if (-not $env:SKYMITT_NO_SHORTCUT) { Write-Host 'Open Skymitt from the Start menu.' }
    Write-Host ''
    Write-Host 'To use it inside Claude Code or Codex, run one of these and restart the program:'
    Write-Host "  claude mcp add --scope user skymitt '--' `"$program`" mcp"
    Write-Host "  codex mcp add skymitt '--' `"$program`" mcp"
}
