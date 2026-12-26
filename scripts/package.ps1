$ErrorActionPreference='Stop'
$stage=New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP "浏览器 测试-$env:GITHUB_RUN_ID")
Copy-Item target/x86_64-pc-windows-msvc/release/BrowserLite.exe,README.md,MCP-Tools.md,LICENSE,NOTICE.md,mcp.json -Destination $stage
$exe=Join-Path $stage BrowserLite.exe
$archive=Join-Path $env:RUNNER_TEMP 'chromium.zip'
Invoke-WebRequest 'https://github.com/xiaozhou26/Chromix/releases/download/v159.0.8154.58/chromix-win-x64.zip' -OutFile $archive
if ((Get-FileHash $archive).Hash -ne '448943ebdc6ab4bcfa8b4b44330a3de37ade285bd23427c70ac8f58884e7dc23'){throw 'Chromium digest mismatch'}
$target=[IO.File]::Open($exe,'Append','Write','None')
try {
    $source=[IO.File]::OpenRead($archive)
    try {$source.CopyTo($target)} finally {$source.Dispose()}
} finally {$target.Dispose()}
Remove-Item -LiteralPath $archive
"Embedded BrowserLite.exe SHA-256 $((Get-FileHash $exe).Hash)"
$requests=@(
 '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"ci","version":"1"}}}'
 '{"jsonrpc":"2.0","method":"notifications/initialized"}'
 '{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}'
 '{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"browserlite","arguments":{"action":"list"}}}'
 '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"browserlite","arguments":{"action":"create"}}}'
 '{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"browserlite","arguments":{"action":"copy"}}}'
 '{"jsonrpc":"2.0","id":5,"method":"shutdown"}'
)
$r=@($requests | & $exe --mcp | ForEach-Object {ConvertFrom-Json -InputObject $_ -Depth 80})
if ($LASTEXITCODE -or $r.Count -ne 6 -or !$r[0].result.protocolVersion -or 'browserlite' -notin $r[1].result.tools.name -or $r[5].id -ne 5){throw 'MCP smoke failed'}
if (($r[2].result.content[0].text | ConvertFrom-Json).environments.Count -ne 0){throw 'First start must be empty'}
$created=$r[3].result.content[0].text | ConvertFrom-Json -Depth 80
if (!$created.network.observed.cores -or !$created.network.observed.memory -or !$created.state.environments[0].config.seed -or !$created.state.environments[0].config.name){throw 'MCP creation did not return a complete profile'}
$ids=@(3,4 | ForEach-Object {($r[$_].result.content[0].text | ConvertFrom-Json).id})
if ($ids[0] -eq $ids[1] -or ($ids -notmatch '^\d{6}$')){throw 'Environment smoke failed'}
$r|ConvertTo-Json -Depth 80 | Set-Content smoke.json
python scripts/browser-smoke.py $exe | Tee-Object -FilePath tests.log -Append
if ($LASTEXITCODE){throw 'Chromium integration failed'}
$before=Get-ChildItem (Join-Path $stage 'data/kernels') -Recurse -Filter chrome.exe
if (!$before) {throw 'Embedded engine not installed'}
& $exe --prepare
if ($LASTEXITCODE -or (Get-Item $before.FullName).CreationTimeUtc -ne $before.CreationTimeUtc) {throw 'Reusable installation failed'}
$zip='BrowserLite-windows-x64.zip'
Compress-Archive -LiteralPath (Get-ChildItem $stage -File).FullName -DestinationPath $zip
"$((Get-FileHash $zip).Hash.ToLowerInvariant())  $zip" | Tee-Object -FilePath "$zip.sha256"
