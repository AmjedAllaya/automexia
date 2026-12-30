$ErrorActionPreference = 'Continue'
cargo test -p rio-vt --test ctrl_l_clear --locked --no-run --message-format=json-render-diagnostics |
  Set-Content -Path "$env:RUNNER_TEMP\build.json"
$exe = (Get-Content "$env:RUNNER_TEMP\build.json" | Where-Object { $_.StartsWith('{') } | ForEach-Object { $_ | ConvertFrom-Json } |
  Where-Object { $_.reason -eq 'compiler-artifact' -and $_.executable -and $_.target.name -eq 'ctrl_l_clear' } | Select-Object -Last 1).executable
"program: $exe"
Copy-Item packaging/windows/conpty-runtime.json "$env:RUNNER_TEMP\new-conpty.json"
foreach ($transport in 'inbox', 'old', 'new') {
  $folder = Join-Path $env:RUNNER_TEMP "probe-$transport"
  New-Item -ItemType Directory -Force $folder | Out-Null
  Copy-Item $exe (Join-Path $folder 'probe.exe')
  if ($transport -ne 'inbox') {
    $recipe = if ($transport -eq 'old') { 'old-conpty.json' } else { "$env:RUNNER_TEMP\new-conpty.json" }
    Copy-Item $recipe packaging/windows/conpty-runtime.json -Force
    python tools/ci/windows_conpty_runtime.py prepare --architecture x64 --destination $folder
  }
  $env:CARGO_MANIFEST_DIR = (Resolve-Path rio-vt).Path
  foreach ($name in 'native_powershell_first_ctrl_l_clears_visible_rows', 'probe_waits_for_prompt') {
    for ($round = 1; $round -le 4; $round++) {
      Push-Location rio-vt
      $output = & (Join-Path $folder 'probe.exe') --ignored --exact $name 2>&1 | Out-String
      $code = $LASTEXITCODE
      Pop-Location
      "PROBE transport=$transport test=$name round=$round exit=$code"
      if ($round -eq 1 -or $code -ne 0) { if ($code -ne 0) { $output.Substring(0, [Math]::Min($output.Length, 3000)) } }
    }
  }
}
Copy-Item "$env:RUNNER_TEMP\new-conpty.json" packaging/windows/conpty-runtime.json -Force
