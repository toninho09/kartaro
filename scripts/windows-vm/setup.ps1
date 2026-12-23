# The first setup of the VM: no sleep of the screen, and ssh with the key of the VM. Windows runs it one time.
Start-Transcript C:\setup.log
powercfg /change monitor-timeout-ac 0
powercfg /change standby-timeout-ac 0
for ($i = 0; $i -lt 5 -and -not (Get-Service sshd -ErrorAction SilentlyContinue); $i++) {
  Add-WindowsCapability -Online -Name OpenSSH.Server~~~~0.0.1.0; Start-Sleep 5
}
New-Item -Force -ItemType Directory C:\ProgramData\ssh | Out-Null
$keys = 'C:\ProgramData\ssh\administrators_authorized_keys'
Copy-Item "$PSScriptRoot\key.pub" $keys -Force
icacls $keys /inheritance:r /grant 'Administrators:F' /grant 'SYSTEM:F'
Set-Service sshd -StartupType Automatic; Start-Service sshd
if (-not (Get-NetFirewallRule -Name kartaro-ssh -ErrorAction SilentlyContinue)) {
  New-NetFirewallRule -Name kartaro-ssh -DisplayName ssh -Direction Inbound -Protocol TCP -LocalPort 22 -Action Allow -Profile Any
}
Set-Content C:\ready.txt ok
Stop-Transcript
