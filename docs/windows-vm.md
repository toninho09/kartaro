# Windows test VM

The CI runs the automatic tests on Windows. It does not show the GUI. This VM is for the tests that need a desktop: the board, the terminal, the agents, the appearance and the speed.

`scripts/windows-vm/vm.sh` makes the VM on Linux from zero. No step needs a click.

## Before you start

| Need | Detail |
|---|---|
| KVM | Your user can write to `/dev/kvm`. |
| Programs | `qemu-system-x86_64`, `qemu-img`, `genisoimage`, `ssh`, `curl`, `python3`, `clang`, `lld` and `llvm`. |
| UEFI | The `edk2-ovmf` package. The script looks in `/usr/share/edk2/x64`. `OVMF=<folder>` changes it. |
| Rust | `rustup target add x86_64-pc-windows-msvc` |
| Disk | About 40 GB in `~/.cache/kartaro-win-vm`. `KARTARO_VM=<folder>` changes the folder. |
| Memory | 7 GB while the VM is on. `MEMORY=5G` and `CPUS=2` change the size. |

The script downloads the Windows 11 Enterprise evaluation from Microsoft (7 GB). It accepts the license of Windows and the license of the Microsoft SDK for you. The evaluation ends after 90 days: then make a new VM.

Only this computer can connect to the VM (`127.0.0.1:2222`). The user is `tester` and the password is `tester`. Do not put real credentials in the VM.

## Make the VM

```sh
vm=scripts/windows-vm/vm.sh
$vm create    # download, install Windows, wait for ssh (about 20 minutes after the download)
$vm tools     # Git for Windows, PowerShell 7, Python
$vm shaders   # compile the shaders of GPUI in the VM
```

`autounattend.xml` answers the questions of the Windows setup. It also turns off the checks for TPM, Secure Boot and the CPU. `setup.ps1` runs at the first login and starts the ssh server.

## Build and test

```sh
$vm build           # cross-build the binary and the tests with cargo-xwin
$vm test            # copy and run all the test programs; it prints only the failures
$vm test merge cli  # run only these programs
$vm gui             # copy the binary and open the board on the desktop
$vm shots           # make the images of docs/images on Windows, in the folder shots of the VM folder
```

- `test` writes the full output in the folder `out`. `LIMIT=200` changes the limit of 100 seconds for each program.
- `test` runs one program at a time. With `JOBS=3`, Git Bash failed one time with `add_item ... errno 1` (`docs/pending.md`, item 38).
- To examine the appearance, compare the folder `shots` with `docs/images`. The font, the window buttons and the page Notifications are different by design.

## Use the VM

```sh
$vm run 'C:\kartaro.exe doctor'       # run a command; LIMIT=200 changes the limit of 60 seconds
$vm put file.txt C:/kt/file.txt       # copy a file to the VM
$vm get C:/kt/gui.log gui.log         # copy a file from the VM
$vm qmp shot screen.png               # image of the screen (1920x1080)
$vm qmp click 1070 99                 # also: click X Y double, click X Y right
$vm qmp drag 610 205 810 300
$vm qmp text "tag:docs"
$vm qmp key ctrl+k ret
$vm stop                              # turn off; `start` and `wait` turn it on again
$vm delete                            # delete the VM and all its files
```

`delete` keeps the Microsoft SDK of cargo-xwin in `~/.cache/cargo-xwin` (about 1.2 GB). Delete that folder too when you do not need it.

The board of the VM uses `KARTARO_HOME=C:\kt`. Set it in each command that must use the same board: `$vm run 'set KARTARO_HOME=C:\kt&& C:\kartaro.exe list'`.

## Test an agent

OpenCode has free models and needs no login. Install Node.js in the VM, then run `npm install -g opencode-ai` and `opencode models`. In the board, use Settings → Agents → "Connect", and select OpenCode in the workflow of a project.

Do these tests in the two shells (Settings → Agents → **Shell**):

1. A card goes to Review with its commit.
2. "Stop" and "Quit" leave no process of the agent. Look with `$vm run tasklist`.
3. "Connect" writes the correct config. `opencode mcp list` shows `kartaro connected`.

## Measure the speed

Build with `cargo xwin build --release` and the same variables as `xwin` in `vm.sh`. Then use `kartaro dev seed 5000` and `kartaro --timing --bench-scroll` (see [development/screenshots.md](development/screenshots.md#performance-runs)). Run them on the desktop, not through ssh. The VM has no GPU, so the scroll is slower than on a real computer.

## Traps

- After the first login, the Start menu is open and covers the board. Close it with `$vm qmp key esc`.
- A program that ssh starts has no window. `desktop.ps1` uses a scheduled task to start it on the desktop.
- Do not put `git.exe` or another program next to `C:\kartaro.exe`. Windows looks first in the folder of the program that starts it. The installer of Git in `C:\` made `kartaro doctor` stop responding.
- Without the shaders, the window does not open: "gpui_renderer_d3d11 was built without compiled shaders". Run `shaders` again after an update of GPUI.
- Without the `rust-embed` options of `vm.sh`, a debug build shows no icons.
- After a double click, Kartaro starts itself again without a console. Set `KARTARO_NO_CONSOLE=1` when a script must follow the process.
