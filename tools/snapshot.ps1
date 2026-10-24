# Usage: powershell -File tools\snapshot.ps1 <name>   -> .snapshots\<name>.zip (no target/node_modules/.snapshots)
param([Parameter(Mandatory)][string]$Name)
$root = Split-Path -Parent $PSScriptRoot
$dest = Join-Path $root ".snapshots"; New-Item -ItemType Directory -Force $dest | Out-Null
$tmp = Join-Path $env:TEMP "gxb-snap-$Name"; if (Test-Path $tmp) { Remove-Item $tmp -Recurse -Force }
robocopy $root $tmp /E /XD target node_modules .snapshots dist .git /XF *.zip /NFL /NDL /NJH /NJS /NP | Out-Null
Compress-Archive -Path "$tmp\*" -DestinationPath (Join-Path $dest "$Name.zip") -Force
Remove-Item $tmp -Recurse -Force
Write-Output "snapshot: $dest\$Name.zip"
