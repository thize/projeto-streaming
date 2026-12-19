$ErrorActionPreference='Stop'
Set-Location "$PSScriptRoot/../.."
$env:_CL_='/Z7'
$env:CARGO_INCREMENTAL='0'
if ((git -C target/rune-src rev-parse HEAD) -ne '974a6c17c2a99c0d04e817ebe3fb7d29394bd37b') {throw 'Rune revision mismatch'}
& ./experimentos/ui/prepare.ps1
cargo build --locked --offline --profile distribution --features ui --example gpui_ab
if ($LASTEXITCODE){throw 'GPUI compile failed'}
Copy-Item experimentos/ui/rune.rs target/rune-src/crates/rune/examples/stream_ab.rs
Push-Location target/rune-src
try {
    cargo build --locked --offline --release -p rune --example stream_ab
    if ($LASTEXITCODE){throw 'Rune compile failed'}
} finally { Pop-Location }

