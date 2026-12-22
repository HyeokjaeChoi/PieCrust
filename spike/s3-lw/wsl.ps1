# The same Linux checks inside a WSL2 distribution on the Windows runner, as an ordinary user.
param([string]$Checks = '')
$PSNativeCommandUseErrorActionPreference = $false; $env:WSL_UTF8 = '1'; $D = 'Ubuntu-26.04'
wsl --version | Select-Object -First 2
$t = Get-Date; wsl --install -d $D --no-launch --web-download | Select-Object -Last 1; "install exit $LASTEXITCODE, $([int]((Get-Date) - $t).TotalSeconds) s"
$src = (wsl -d $D -u root -- wslpath -a ($PSScriptRoot -replace '\\', '/')).Trim()
wsl -d $D -u root -- bash "$src/wsl_setup.sh" $src; if ($LASTEXITCODE) { exit 1 }
wsl -d $D -u dev -- bash -lc "cd ~/s3-lw && ./lx.sh $Checks"; $r = $LASTEXITCODE
wsl --shutdown; Start-Sleep 5
$v = 1..5 | ForEach-Object { wsl --shutdown; Start-Sleep 3; (Measure-Command { wsl -d $D -u dev -- true }).TotalMilliseconds }; "WSL cold start ms: $(($v | ForEach-Object { [int]$_ }) -join ', ')"
"WSL VM memory MB: $((Get-Process vmmemWSL, vmmem -ErrorAction Ignore | ForEach-Object { [int]($_.WorkingSet64 / 1MB) }) -join ', ')"
exit $r
