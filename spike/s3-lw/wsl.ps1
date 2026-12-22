# Can the hosted runner run a WSL2 distribution at all?
$PSNativeCommandUseErrorActionPreference = $false; $env:WSL_UTF8 = '1'
wsl --version; wsl --status; wsl --list --online
$t = Get-Date; wsl --install -d Ubuntu-26.04 --no-launch --web-download; "install exit $LASTEXITCODE, $(((Get-Date) - $t).TotalSeconds) s"
$t = Get-Date; wsl -d Ubuntu-26.04 -u root -- bash -c 'uname -r; . /etc/os-release; echo $PRETTY_NAME; id; cat /proc/sys/user/max_user_namespaces; command -v bwrap git python3 node; ls /mnt /run/WSL; ls /proc/sys/fs/binfmt_misc'; "first start exit $LASTEXITCODE, $(((Get-Date) - $t).TotalSeconds) s"
wsl -l -v
