# Runs the named Python scripts as the runner's administrator, then as a new standard user.
param([string[]]$Scripts, [string]$Roles = 'admin,std')
$ErrorActionPreference = 'Stop'; $PSNativeCommandUseErrorActionPreference = $false
$b = 'C:\s3'; New-Item -ItemType Directory -Force "$b\bin", "$b\h", "$b\pi", "$b\std", "$b\admin" | Out-Null
Copy-Item "$PSScriptRoot\*" "$b\h" -Recurse -Force
rustc -O --edition 2021 -o "$b\bin\winbox.exe" "$PSScriptRoot\winbox.rs"; if ($LASTEXITCODE) { throw 'rustc failed' }
Copy-Item "$PSScriptRoot\package*.json" "$b\pi"
Push-Location "$b\pi"; npm ci --ignore-scripts --no-audit --no-fund | Out-Null; if ($LASTEXITCODE) { throw 'npm failed' }; Pop-Location
Copy-Item "$env:ProgramFiles\nodejs\node.exe" "$b\bin"
# What an installer would do: programs readable by every AppContainer (and by the standard user)
foreach ($d in 'bin', 'pi', 'h') { icacls "$b\$d" /grant '*S-1-1-0:(OI)(CI)RX' '*S-1-15-2-1:(OI)(CI)RX' /T /Q | Out-Null; if ($LASTEXITCODE) { throw 'icacls failed' } }
$py = (Get-Command python).Source; $fail = 0
if ($Roles -match 'admin') { foreach ($s in $Scripts) { "##### admin $s"; & $py -u "$b\h\$s" admin; if ($LASTEXITCODE) { $fail++ } } }
if ($Roles -match 'std') {
  $pw = 'Aa1!' + [guid]::NewGuid().ToString('N').Substring(0, 10)   # throwaway VM account, never printed
  net user sbxstd $pw /add /y | Out-Null; icacls "$b\std" /grant 'sbxstd:(OI)(CI)F' | Out-Null
  $cred = [pscredential]::new("$env:COMPUTERNAME\sbxstd", (ConvertTo-SecureString $pw -AsPlainText -Force))
  foreach ($s in $Scripts) {
    "##### std $s"
    # the new user's own folders: Start-Process -Credential passes this process's environment on
    $c = "foreach (`$v in @{USERPROFILE='UserProfile';APPDATA='ApplicationData';LOCALAPPDATA='LocalApplicationData'}.GetEnumerator()) { Set-Item env:`$(`$v.Key) ([Environment]::GetFolderPath(`$v.Value)) }; `$env:TEMP = `$env:TMP = `$env:LOCALAPPDATA + '\Temp'; & '$py' -u '$b\h\$s' std; exit `$LASTEXITCODE"
    $p = Start-Process "$PSHOME\pwsh.exe" -ArgumentList '-NoProfile', '-EncodedCommand', ([Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($c))) -Credential $cred -LoadUserProfile -WorkingDirectory "$b\std" -RedirectStandardOutput "$b\std.out" -RedirectStandardError "$b\std.err" -PassThru
    if (-not $p.WaitForExit(600000)) { $p.Kill($true); 'TIMEOUT'; $fail++ } elseif ($p.ExitCode) { $fail++ }
    Get-Content "$b\std.out", "$b\std.err"
  }
}
"failed scripts: $fail"; exit $fail
