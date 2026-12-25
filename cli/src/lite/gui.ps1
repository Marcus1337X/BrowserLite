$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Windows.Forms
[Windows.Forms.Application]::EnableVisualStyles()
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
$exe=$env:BROWSERLITE_EXE
$form=New-Object Windows.Forms.Form
$form.Text='BrowserLite  ·  只读监视器'
$form.Size=New-Object Drawing.Size(960,680)
$form.Font=New-Object Drawing.Font('Microsoft YaHei UI',10)
$form.StartPosition='CenterScreen'
$tabs=New-Object Windows.Forms.TabControl
$tabs.Dock='Fill'
$form.Controls.Add($tabs)
$views=@()
foreach($title in '概览','环境','MCP','日志'){
 $page=New-Object Windows.Forms.TabPage($title)
 $box=New-Object Windows.Forms.RichTextBox
 $box.Dock='Fill'
 $box.ReadOnly=$true
 $box.BackColor='White'
 $box.ForeColor='#173650'
 $box.BorderStyle='None'
 $box.DetectUrls=$false
 $page.Controls.Add($box)
 $tabs.TabPages.Add($page)
 $views+=$box
}
$search=New-Object Windows.Forms.TextBox
$search.Dock='Top'
$tabs.TabPages[1].Controls.Add($search)
$conf=@{mcpServers=@{BrowserLite=@{command=$exe;args=@('--mcp')}}}|ConvertTo-Json -Depth 6
$codex="[mcp_servers.BrowserLite]\r\ncommand = '$exe'\r\nargs = ['--mcp']".Replace('\r\n',[Environment]::NewLine)
function Update-BrowserLite {
 $s=& $exe --status | ConvertFrom-Json
 $active=@($s.environments | Where-Object owner)
 $entries=foreach($e in $s.environments){
  $line=$e|ConvertTo-Json -Depth 10
  if($line.IndexOf($search.Text,[StringComparison]::OrdinalIgnoreCase) -ge 0){$line}
 }
 $dir=Join-Path (Split-Path $exe) data
 $size=(Get-ChildItem -LiteralPath $dir -File -Recurse -ErrorAction SilentlyContinue|Measure-Object Length -Sum).Sum
 $ps=Get-Process BrowserLite,chrome -ErrorAction SilentlyContinue | Where-Object {$_.Path -eq $exe -or ($_.Path -and $_.Path.StartsWith("$dir\"))}
 $usage=$ps|Select-Object Id,ProcessName,CPU,@{n='MiB';e={[Math]::Round($_.WorkingSet64/1mb,1)}}|Format-Table|Out-String
 $texts=@(
 ("BrowserLite   /   已占用环境 {0}    数据目录 {1:N1} MiB`r`n进程 CPU 累计秒数与工作集`r`n{2}" -f $active.Count,($size/1mb),$usage)
 ("输入名称或编号搜索，选中文字后按 Ctrl+C 复制。"+[Environment]::NewLine+($entries -join [Environment]::NewLine))
 ("Codex"+[Environment]::NewLine+$codex+[Environment]::NewLine+"Claude Code"+[Environment]::NewLine+$conf+[Environment]::NewLine+($s.stats|Format-Table|Out-String))
 ($s.log|ConvertTo-Json -Depth 15)
 )
 for($i=0;$i -lt 4;$i++){if($views[$i].Text -ne $texts[$i]){$views[$i].Text=$texts[$i]}}
}
$timer=New-Object Windows.Forms.Timer
$timer.Interval=5000
$timer.Add_Tick({Update-BrowserLite})
$search.Add_TextChanged({Update-BrowserLite})
$form.Add_Shown({
 $views[0].Text='正在准备内置指纹内核，首次打开会校验并解压文件，请稍候。'
 $form.Refresh()
 $startup=New-Object Diagnostics.ProcessStartInfo
 $startup.FileName=$exe
 $startup.Arguments='--prepare'
 $startup.UseShellExecute=$false
 $startup.CreateNoWindow=$true
 $startup.RedirectStandardOutput=$true
 $startup.StandardOutputEncoding=[Text.Encoding]::UTF8
 $proc=[Diagnostics.Process]::Start($startup)
 $script:prepare=$proc
 $script:boot=New-Object Windows.Forms.Timer
 $script:boot.Interval=300
 $script:boot.Add_Tick({
  if (!$script:prepare.HasExited){return}
  $script:boot.Stop()
  if ($script:prepare.ExitCode -ne 0){
    $views[0].Text="首次启动失败。请检查目录写入权限和可用空间。"+[Environment]::NewLine+$script:prepare.StandardOutput.ReadToEnd()
  }else{Update-BrowserLite;$timer.Start()}
  $script:prepare.Dispose()
 })
 $script:boot.Start()
})
[void]$form.ShowDialog()
$timer.Dispose()
$form.Dispose()
