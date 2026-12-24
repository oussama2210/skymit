# Makes Rust available in this terminal only. Run it with a leading dot: . .\dev.ps1
# Changes no Windows settings, so deleting the folder $dev removes everything.
# To use another folder, write its path into a file named .dev-folder.
$dev = "$PSScriptRoot\.dev"
if (Test-Path "$PSScriptRoot\.dev-folder") { $dev = (Get-Content "$PSScriptRoot\.dev-folder" -TotalCount 1).Trim() }
$env:RUSTUP_HOME = "$dev\rustup"
$env:CARGO_HOME = "$dev\cargo"
$env:CARGO_TARGET_DIR = "$dev\target"
if (($env:Path -split ';') -notcontains "$dev\cargo\bin") { $env:Path = "$dev\cargo\bin;$env:Path" }
# Links with the linker that ships with Rust, so no C toolchain is needed.
$env:CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER = 'rust-lld'
