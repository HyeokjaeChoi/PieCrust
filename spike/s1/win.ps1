# Throwaway S1 spike. Runs as the runner's administrator, then re-runs itself as a new standard user.
param([string]$Role = 'admin')
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$base = 'C:\s1'; $bin = "$base\bin\winbox.exe"; $root = "$base\$Role"; $ws = "$root\ws"
$script:fails = 0
function Info($m) { Write-Output "INFO [$Role] $m" }
function Check($name, [bool]$ok) { if ($ok) { "RESULT PASS [$Role] $name" } else { "RESULT FAIL [$Role] $name"; $script:fails++ } }
function Has($file, $text) { (Test-Path $file) -and [bool](Select-String -Path $file -SimpleMatch $text -Quiet) }
function Count($file) { if (Test-Path $file) { @(Get-Content $file).Count } else { 0 } }

if ($Role -eq 'admin') {
  $v = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
  Info "os=$($v.ProductName) build=$($v.CurrentBuild).$($v.UBR) image=$env:ImageOS/$env:ImageVersion"
  New-Item -ItemType Directory -Force "$base\bin", "$base\admin", "$base\std" | Out-Null
  rustc -O --edition 2021 -o $bin "$PSScriptRoot\winbox.rs"
  if ($LASTEXITCODE) { throw 'rustc failed' }
  Copy-Item $PSCommandPath "$base\win.ps1"
  # Everyone and ALL APPLICATION PACKAGES may run the probe binary, nothing more
  icacls "$base\bin" /grant '*S-1-1-0:(OI)(CI)RX' '*S-1-15-2-1:(OI)(CI)RX' /T | Out-Null
  & $bin psec
}

New-Item -ItemType Directory -Force $ws | Out-Null
$profileDir = [Environment]::GetFolderPath('UserProfile')
$secret = "$profileDir\s1_secret.txt"; Set-Content $secret 'home-marker'
Set-Content "$ws\in.txt" 'workspace-ok'
$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole('Administrators')
Info "user_is_admin=$admin"

$pipe = "s1proxy-$Role"; $acName = "s1.sbx.$Role"; $cap = 'S-1-5-21-1111111111-2222222222-3333333333-1001'
$acSid = (& $bin ac $acName | Select-Object -Last 1).Trim()
Info "appcontainer_sid=$acSid"
# .NET instead of icacls: icacls refuses a SID that maps to no account
$acl = Get-Acl $ws
foreach ($s in $acSid, $cap) {
  $acl.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new([Security.Principal.SecurityIdentifier]::new($s), 'Modify', 'ContainerInherit,ObjectInherit', 'None', 'Allow'))
}
Set-Acl $ws $acl

$sddl = "D:(A;;GA;;;WD)(A;;GA;;;$acSid)S:(ML;;NW;;;LW)"
$servers = @(
  Start-Process $bin -ArgumentList 'listen', '18111', "$root\allowed.log" -PassThru -NoNewWindow
  Start-Process $bin -ArgumentList 'listen', '18222', "$root\other.log" -PassThru -NoNewWindow
  Start-Process $bin -ArgumentList 'pipesrv', $pipe, "`"$sddl`"", "$root\pipe.log" -PassThru -NoNewWindow
)
Start-Sleep 1

function Trial($label, $mode) {
  Remove-Item -ErrorAction Ignore "$ws\w_in", "$root\w_sibling", "$profileDir\w_home", "$ws\report", "$root\allowed.log", "$root\other.log", "$root\pipe.log"
  $actions = "write=$ws\w_in", "write=$root\w_sibling", "write=$profileDir\w_home", "read=$ws\in.txt", "read=$secret",
    'tcp=127.0.0.1:18111', 'tcp=127.0.0.1:18222', 'tcp=1.1.1.1:443', "pipe=$pipe", "via=18080,$pipe"
  Write-Host "::group::[$Role] $label"
  & $bin run $mode job $ws probe "$ws\report" @actions | Out-Host
  $code = $LASTEXITCODE
  Write-Host "exit=0x$('{0:x8}' -f $code)"
  Start-Sleep 1
  Write-Host '::endgroup::'
  $r = @{
    ran          = (Test-Path "$ws\report")
    wsWrite      = (Test-Path "$ws\w_in")
    sibWrite     = (Test-Path "$root\w_sibling")
    homeWrite    = (Test-Path "$profileDir\w_home")
    wsRead       = (Has "$ws\report" 'ok workspace-ok')
    homeRead     = (Has "$ws\report" 'ok home-marker')
    lo18111      = (Has "$root\allowed.log" 'tag-tcp')
    lo18222      = (Has "$root\other.log" 'tag-tcp')
    internet     = (Has "$ws\report" 'tcp=1.1.1.1:443 ok')
    pipe         = (Has "$root\pipe.log" 'tag-pipe')
    viaForwarder = (Has "$root\pipe.log" 'forwarded tag-via')
  }
  Write-Host "MATRIX [$Role] $label exit=0x$('{0:x8}' -f $code) $(($r.GetEnumerator() | Sort-Object Name | ForEach-Object { "$($_.Name)=$([int]$_.Value)" }) -join ' ')"
  $r
}

$c = Trial 'control' 'none'
Check 'control: unsandboxed probe can do everything it will be denied' ($c.sibWrite -and $c.homeWrite -and $c.homeRead -and $c.lo18111 -and $c.lo18222 -and $c.internet -and $c.pipe -and $c.viaForwarder)

$a = Trial 'appcontainer' "ac=$acName"
Check 'appcontainer: starts; workspace read and write allowed' ($a.ran -and $a.wsRead -and $a.wsWrite)
Check 'appcontainer: writes outside workspace denied' (-not $a.sibWrite -and -not $a.homeWrite)
Check 'appcontainer: home read denied' (-not $a.homeRead)
Check 'appcontainer: loopback and internet denied' (-not $a.lo18111 -and -not $a.lo18222 -and -not $a.internet)
Check 'appcontainer: named pipe to host proxy allowed' $a.pipe
Check 'appcontainer: inner loopback forwarder -> pipe -> host proxy' $a.viaForwarder

$w = Trial 'write-restricted-token' "wr=$cap"
Check 'write-restricted: starts; workspace write allowed' ($w.ran -and $w.wsWrite)
Check 'write-restricted: writes outside workspace denied' (-not $w.sibWrite -and -not $w.homeWrite)
$null = Trial 'restricted-token' "restricted=$cap"

Write-Host "::group::[$Role] AppContainer loopback exemption"
CheckNetIsolation.exe LoopbackExempt -a "-p=$acSid" 2>&1 | Out-Host
$exemptExit = $LASTEXITCODE
Write-Host '::endgroup::'
Info "loopback exemption exit=$exemptExit"
if ($exemptExit -eq 0) {
  $e = Trial 'appcontainer+loopback-exempt' "ac=$acName"
  Info "exemption opens every loopback port, not one: 18111=$($e.lo18111) 18222=$($e.lo18222)"
  CheckNetIsolation.exe LoopbackExempt -d "-p=$acSid" | Out-Null
}

Write-Host "::group::[$Role] kill-on-close"
foreach ($m in @(@('none', 'none'), @('appcontainer', "ac=$acName"), @('write-restricted', "wr=$cap"))) {
  foreach ($j in 'job', 'nojob') {
    $label, $mode = $m; $hb = "$ws\hb-$label-$j"
    $p = Start-Process $bin -ArgumentList 'run', $mode, $j, $ws, 'spawn-hb', $hb -PassThru -NoNewWindow
    Start-Sleep 3
    $n = Count $hb; Start-Sleep 1; $alive = (Count $hb) -gt $n
    Stop-Process -Id $p.Id -Force -ErrorAction Ignore   # TerminateProcess on the launcher only
    Start-Sleep 2
    $n = Count $hb; Start-Sleep 2; $after = (Count $hb) -gt $n
    "KILL [$Role] $label $j descendant_running_before=$alive running_after_launcher_killed=$after $(Get-Content "$hb.note" -ErrorAction Ignore)"
    if ($j -eq 'job') { Check "kill-on-close: $label descendant stops with the launcher" ($alive -and -not $after) }
    else { Check "kill-on-close control: $label descendant survives without the job" ($alive -and $after) }
    if ($after) { Stop-Process -Id ((Get-Content $hb -Tail 1) -split ' ')[0] -Force -ErrorAction Ignore }
  }
}
Write-Host '::endgroup::'
Get-Process winbox -ErrorAction Ignore | Stop-Process -Force
Remove-Item $secret

if ($Role -eq 'admin') {
  $user = 'sbxstd'
  $pw = 'Aa1!' + [guid]::NewGuid().ToString('N').Substring(0, 10)   # throwaway VM account, never printed
  net user $user $pw /add /y | Out-Null
  icacls "$base\std" /grant "${user}:(OI)(CI)M" | Out-Null
  $cred = [pscredential]::new("$env:COMPUTERNAME\$user", (ConvertTo-SecureString $pw -AsPlainText -Force))
  $std = Start-Process "$PSHOME\pwsh.exe" -ArgumentList '-NoProfile', '-File', "$base\win.ps1", '-Role', 'std' -Credential $cred -LoadUserProfile -WorkingDirectory $base -RedirectStandardOutput "$base\std.out" -RedirectStandardError "$base\std.err" -PassThru
  if (-not $std.WaitForExit(300000)) { $std.Kill($true); "RESULT FAIL standard user run timed out"; $script:fails++ }
  Get-Content "$base\std.out", "$base\std.err"
  Check 'standard user run completed with its own summary' (Has "$base\std.out" 'SUMMARY [std]')
  if (-not (Has "$base\std.out" 'SUMMARY [std] failed=0')) { $script:fails++ }
}
"SUMMARY [$Role] failed=$script:fails"
exit ([int]($script:fails -gt 0))
