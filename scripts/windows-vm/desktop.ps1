# Runs C:\dl\<name>.cmd on the desktop of the user. A program that ssh starts has no window.
# Each command file has its own task: Windows does not start a task that already runs.
param($name)
schtasks /Create /F /TN "kartaro-$name" /TR "C:\dl\$name.cmd" /SC ONCE /ST 23:59 /IT 2>$null | Out-Null
schtasks /Run /TN "kartaro-$name" | Out-Null
