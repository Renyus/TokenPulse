#requires -Version 7.0
param([string]$MakeNSIS="makensis.exe",[switch]$Offline)
$ErrorActionPreference="Stop"
$oldFlags=$env:CARGO_ENCODED_RUSTFLAGS
Push-Location -LiteralPath $PSScriptRoot
try {
    $opts=@('--locked')
    if ($Offline) { $opts+='--offline' }
    $cargoHome=if($env:CARGO_HOME){$env:CARGO_HOME}else{Join-Path $HOME '.cargo'}
    $flags=@('-C','target-feature=+crt-static')
    foreach($prefix in @($HOME,$cargoHome,$PSScriptRoot)) {
        $flags+="--remap-path-prefix=$prefix=LOCAL"
        $flags+="--remap-path-prefix=$($prefix.Replace('\','/'))=LOCAL"
    }
    $env:CARGO_ENCODED_RUSTFLAGS=$flags -join [char]31
    cargo test --release @opts
    if($LASTEXITCODE){ throw 'Tests failed' }
    cargo build --release @opts
    if($LASTEXITCODE){ throw 'Build failed' }
    $meta=cargo metadata --format-version 1 --filter-platform x86_64-pc-windows-msvc @opts | ConvertFrom-Json
    if($LASTEXITCODE){ throw 'Could not read build metadata' }
    $null=New-Item -ItemType Directory -Path dist -Force
    $exe=Join-Path $meta.target_directory 'release/TokenPulse.exe'
    $bytes=[IO.File]::ReadAllBytes($exe)
    foreach($encoding in @([Text.Encoding]::UTF8,[Text.Encoding]::Unicode)) {
        $data=$encoding.GetString($bytes)
        foreach($prefix in @($HOME,$cargoHome,$PSScriptRoot)) {
            if($data.Contains($prefix,[StringComparison]::OrdinalIgnoreCase)){throw 'Build contains a local path'}
        }
    }
    Copy-Item -LiteralPath $exe -Destination 'dist/TokenPulse.exe' -Force
    $notices=foreach($crate in $meta.packages | Where-Object source | Sort-Object name,version){
        $dir=Split-Path $crate.manifest_path
        $files=Get-ChildItem -LiteralPath $dir -File | Where-Object Name -Match '^license($|[.]|-(mit|unicode)$)'
        if(!$files){throw "Missing license for $($crate.name)"}
        "=== $($crate.name) $($crate.version) ==="
        foreach($file in $files){ Get-Content -LiteralPath $file.FullName -Raw -Encoding utf8 }
        if($crate.name -eq 'zstd-sys'){Get-Content -LiteralPath (Join-Path $dir 'zstd/LICENSE') -Raw -Encoding utf8}
    }
    $notices | Set-Content -LiteralPath 'dist/THIRD-PARTY-NOTICES.txt' -Encoding utf8
    & $MakeNSIS /V2 installer.nsi
    if($LASTEXITCODE){ throw 'Installer build failed' }
    $portable='dist/TokenPulse-1.1.0-windows-x64.zip'
    Compress-Archive -LiteralPath 'dist/TokenPulse.exe','使用说明.md','dist/THIRD-PARTY-NOTICES.txt' -DestinationPath $portable -Force
    $sums=foreach($file in @($portable,'dist/TokenPulse-Setup-1.1.0-x64.exe','dist/TokenPulse.exe')){
        (Get-FileHash -Algorithm SHA256 -LiteralPath $file).Hash.ToLowerInvariant()+'  '+(Split-Path $file -Leaf)
    }
    $sums | Set-Content -LiteralPath 'dist/SHA256SUMS.txt' -Encoding ascii
    $sums
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS=$oldFlags
    Pop-Location
}
