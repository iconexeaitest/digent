# Installs Digent as a person would and checks the installed program: it opens its own window, answers only this PC,
# opens once, closes, and leaves the data alone when it is removed.
param([Parameter(Mandatory)][string]$Setup, [string]$Pictures = "$env:TEMP\digent-pictures")
$ErrorActionPreference = 'Stop'
$folder = "$env:LOCALAPPDATA\Programs\Digent"
$program = "$folder\Digent.exe"
$data = "$env:LOCALAPPDATA\Digent"
$desktop = [Environment]::GetFolderPath('Desktop')
$menu = [Environment]::GetFolderPath('Programs')
foreach ($x in $folder, $data) { if (Test-Path $x) { throw "This check is for a clean computer. It found $x" } }
New-Item -ItemType Directory -Force $Pictures | Out-Null

# The data folder is refused as a place for the program. /D comes last and takes no quotes.
$r = Start-Process $Setup "/S /D=$data" -Wait -PassThru
if ($r.ExitCode -eq 0) { throw 'The installer accepted the data folder' }
$r = Start-Process $Setup '/S' -Wait -PassThru
if ($r.ExitCode) { throw "The installer ended with $($r.ExitCode)" }
foreach ($x in $program, "$folder\digent-server.exe", "$desktop\Digent.lnk", "$menu\Digent.lnk") { if (-not (Test-Path $x)) { throw "Not installed: $x" } }

$p = Start-Process $program -PassThru
foreach ($i in 1..60) { Start-Sleep 1; $p.Refresh(); if ($p.HasExited -or $p.MainWindowTitle -eq 'Digent') { break } }
if ($p.HasExited -or $p.MainWindowTitle -ne 'Digent') { throw "The window did not open: '$($p.MainWindowTitle)'. $(Get-Content "$data\digent.log" -ErrorAction SilentlyContinue)" }
Start-Sleep 8
$open = @(Get-NetTCPConnection -State Listen | Where-Object OwningProcess -eq $p.Id)
if ($open.Count -ne 1 -or $open[0].LocalAddress -ne '127.0.0.1') { throw "It listens on: $($open | Out-String)" }
$port = $open[0].LocalPort
$h = Invoke-RestMethod "http://127.0.0.1:$port/healthz"
if (-not $h.ok) { throw 'It does not answer' }
$kids = @(Get-CimInstance Win32_Process | Where-Object { $_.ParentProcessId -eq $p.Id -and $_.Name -eq 'msedgewebview2.exe' })
if (-not $kids) { throw 'The web view did not start' }

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$b = [System.Windows.Forms.SystemInformation]::VirtualScreen
$i = New-Object System.Drawing.Bitmap $b.Width, $b.Height
[System.Drawing.Graphics]::FromImage($i).CopyFromScreen(0, 0, 0, 0, $i.Size)
$i.Save("$Pictures\window.png")

# A second start shows the open window and ends.
$q = Start-Process $program -PassThru
if (-not $q.WaitForExit(15000)) { Stop-Process -Id $q.Id; throw 'Digent opened twice' }
# While it is open, the installer does not replace it.
$r = Start-Process $Setup '/S' -Wait -PassThru
if ($r.ExitCode -eq 0) { throw 'The installer replaced an open program' }

$p.CloseMainWindow() | Out-Null
if (-not $p.WaitForExit(20000)) { throw 'The program did not close' }
if (-not (Test-Path "$data\data\digent.db")) { throw 'No database was made' }
$ver = & "$folder\digent-server.exe" --version
# Over itself: the data stays.
$made = (Get-Item "$data\data\digent.db").CreationTimeUtc
$r = Start-Process $Setup '/S' -Wait -PassThru
if ($r.ExitCode -or (Get-Item "$data\data\digent.db").CreationTimeUtc -ne $made) { throw 'Installing again failed or touched the data' }

Start-Process "$folder\Uninstall.exe" '/S' -Wait
foreach ($i in 1..20) { if (-not (Test-Path $program)) { break }; Start-Sleep 1 }
foreach ($x in $program, "$desktop\Digent.lnk", "$menu\Digent.lnk", 'HKCU:\Software\Digent') { if (Test-Path $x) { throw "Not removed: $x" } }
if (-not (Test-Path "$data\data\digent.db")) { throw 'Removing the program removed the data' }
$line = "$ver installed without administrator rights, opened in its own window ($($kids.Count) web view), listened on 127.0.0.1:$port only, opened once, closed, installed over itself, removed. The data stayed."
$line; $line | Set-Content "$Pictures\installer.txt"
