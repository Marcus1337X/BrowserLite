$ErrorActionPreference='Stop'
$stage=New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP "浏览器 测试-$env:GITHUB_RUN_ID")
Copy-Item target/x86_64-pc-windows-msvc/release/BrowserLite.exe,README.md,LICENSE,NOTICE.md,mcp.json -Destination $stage
$exe=Join-Path $stage BrowserLite.exe
$requests=@(
 '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"ci","version":"1"}}}'
 '{"jsonrpc":"2.0","method":"notifications/initialized"}'
 '{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}'
 '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"browserlite","arguments":{"action":"create","config":{"mode":"random"}}}}'
 '{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"browserlite","arguments":{"action":"copy"}}}'
 '{"jsonrpc":"2.0","id":5,"method":"shutdown"}'
)
$r=@($requests | & $exe --mcp | ForEach-Object {ConvertFrom-Json -InputObject $_ -Depth 80})
if ($LASTEXITCODE -or $r.Count -ne 5 -or !$r[0].result.protocolVersion -or 'browserlite' -notin $r[1].result.tools.name -or $r[4].id -ne 5){throw 'MCP smoke failed'}
$ids=@(2,3 | ForEach-Object {($r[$_].result.content[0].text | ConvertFrom-Json).id})
if ($ids[0] -eq $ids[1] -or ($ids -notmatch '^\d{6}$')){throw 'Environment smoke failed'}
$r|ConvertTo-Json -Depth 80 | Set-Content smoke.json
$archive=Join-Path $env:RUNNER_TEMP 'chromium.zip'
Invoke-WebRequest 'https://github.com/adryfish/fingerprint-chromium/releases/download/150.0.7871.186/ungoogled-chromium_150.0.7871.186-1.1_windows_x64.zip' -OutFile $archive
if ((Get-FileHash $archive).Hash -ne '4d549c326e51ebbabf562fd365eb5380d9d4a81200da2c60f075c688d9a77e03'){throw 'Chromium digest mismatch'}
python scripts/browser-smoke.py $exe $archive | Tee-Object -FilePath tests.log -Append
if ($LASTEXITCODE){throw 'Chromium integration failed'}
$zip='BrowserLite-windows-x64.zip'
Compress-Archive -LiteralPath (Get-ChildItem $stage -File).FullName -DestinationPath $zip
"$((Get-FileHash $zip).Hash.ToLowerInvariant())  $zip" | Tee-Object -FilePath "$zip.sha256"
