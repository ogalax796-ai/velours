# Fabrique Velours.exe et version.txt, les deux fichiers que lit le bouton de mise a jour.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
# Le .exe est public : il ne doit pas contenir le nom de l'utilisateur du PC.
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = "--remap-path-prefix=$env:USERPROFILE=pc"
$dossier = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "$PSScriptRoot\target" }
# Le module d'abord : Velours.exe le contient.
cargo build --release --manifest-path module/Cargo.toml --target-dir "$dossier/module"
if ($LASTEXITCODE) { throw 'La fabrication du module a echoue.' }
Copy-Item "$dossier/module/release/velours_module.dll" assets/module.dll -Force
cargo build --release
if ($LASTEXITCODE) { throw 'La fabrication a echoue.' }
Copy-Item "$dossier/release/velours.exe" Velours.exe -Force
$texte = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes("$PSScriptRoot\Velours.exe"))
if ($texte.Contains($env:USERPROFILE)) { throw 'Le .exe contient encore le chemin de ce PC.' }
$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
[IO.File]::WriteAllText("$PSScriptRoot\version.txt", "$version $((Get-Item Velours.exe).Length)`n")
"Pret : version $version"
