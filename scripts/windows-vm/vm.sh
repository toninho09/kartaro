#!/bin/bash
# The Windows 11 VM for manual tests. docs/windows-vm.md explains each command.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
export KARTARO_VM=${KARTARO_VM:-$HOME/.cache/kartaro-win-vm}
vm=$KARTARO_VM
iso_url='https://go.microsoft.com/fwlink/?linkid=2334167&clcid=0x409&culture=en-us&country=us'
python_url=https://www.python.org/ftp/python/3.13.1/python-3.13.1-embed-amd64.zip
ovmf=${OVMF:-/usr/share/edk2/x64}
exe=$vm/target/x86_64-pc-windows-msvc/debug/kartaro.exe
ssh_options=(-i "$vm/key" -o BatchMode=yes -o ConnectTimeout=5 -o StrictHostKeyChecking=accept-new
    -o "UserKnownHostsFile=$vm/known_hosts" -o LogLevel=ERROR)

run() { timeout "${LIMIT:-60}" ssh "${ssh_options[@]}" -p 2222 tester@127.0.0.1 "$@"; }
put() { scp -q "${ssh_options[@]}" -P 2222 "${@:1:$#-1}" "tester@127.0.0.1:${*: -1}"; }
get() { scp -q "${ssh_options[@]}" -P 2222 "tester@127.0.0.1:$1" "$2"; }
qmp() { python3 "$here/qmp.py" "$@"; }
is_on() { [ -f "$vm/qemu.pid" ] && kill -0 "$(cat "$vm/qemu.pid")" 2>/dev/null; }

start() {
    is_on && { echo "the VM is on"; return; }
    (cd "$vm" && qemu-system-x86_64 -name kartaro-win -enable-kvm -machine q35 \
        -cpu host,hv_relaxed,hv_vapic,hv_spinlocks=0x1fff,hv_time -smp "${CPUS:-4}" -m "${MEMORY:-7G}" \
        -drive if=pflash,format=raw,readonly=on,file="$ovmf/OVMF_CODE.4m.fd" -drive if=pflash,format=raw,file=vars.fd \
        -drive file=win.qcow2,if=none,id=d0,cache=unsafe,discard=unmap \
        -device ich9-ahci,id=sata -device ide-hd,drive=d0,bus=sata.0,bootindex=1 \
        -drive file=win11.iso,if=none,id=c0,media=cdrom,readonly=on -device ide-cd,drive=c0,bus=sata.1,bootindex=2 \
        -drive file=answer.iso,if=none,id=c1,media=cdrom,readonly=on -device ide-cd,drive=c1,bus=sata.2 \
        -netdev user,id=n0,hostfwd=tcp:127.0.0.1:2222-:22 -device e1000e,netdev=n0 \
        -device qemu-xhci -device usb-tablet -vga none -device VGA,edid=on,xres=1920,yres=1080,vgamem_mb=64 \
        -display none -qmp unix:qmp.sock,server=on,wait=off -pidfile qemu.pid -daemonize)
}

wait_ready() {
    for _ in $(seq 300); do
        if LIMIT=10 run 'type C:\ready.txt' 2>/dev/null | grep -q ok; then echo "the VM is ready"; return; fi
        is_on || { echo "the VM is off"; return 1; }
        sleep 6
    done
    echo "the VM is not ready; look at the screen with: $0 qmp shot screen.png"
    return 1
}

create() {
    [ -f "$vm/win.qcow2" ] && { echo "$vm has a VM; delete it first"; return 1; }
    mkdir -p "$vm/answer"
    [ -f "$vm/win11.iso" ] || { curl -L --fail --retry 5 -C - -o "$vm/win11.iso.part" "$iso_url" && mv "$vm/win11.iso.part" "$vm/win11.iso"; }
    [ -f "$vm/key" ] || ssh-keygen -q -t ed25519 -N '' -C kartaro-vm -f "$vm/key"
    cp "$vm/key.pub" "$here/autounattend.xml" "$vm/answer/"
    sed 's/$/\r/' "$here/setup.ps1" > "$vm/answer/setup.ps1"
    genisoimage -quiet -J -r -V ANSWER -o "$vm/answer.iso" "$vm/answer"
    cp "$ovmf/OVMF_VARS.4m.fd" "$vm/vars.fd"
    qemu-img create -q -f qcow2 "$vm/win.qcow2" 64G
    start
    # The DVD starts only after a key: "Press any key to boot from CD or DVD". The key must not be Enter: when
    # the setup opens fast, Enter selects its button "Cancel".
    for _ in $(seq 14); do qmp key a; sleep 1; done
    wait_ready
}

asset() {
    curl -sSfL "https://api.github.com/repos/$1/releases/latest" |
        python3 -c 'import json,re,sys; print(next(a["browser_download_url"] for a in json.load(sys.stdin)["assets"] if re.search(sys.argv[1], a["name"])))' "$2"
}

tools() {
    mkdir -p "$vm/dl"
    curl -sSfL -o "$vm/dl/git-setup.exe" "$(asset git-for-windows/git '^Git-[0-9.]+-64-bit\.exe$')"
    curl -sSfL -o "$vm/dl/pwsh.zip" "$(asset PowerShell/PowerShell 'win-x64\.zip$')"
    curl -sSfL -o "$vm/dl/python.zip" "$python_url"
    run 'mkdir C:\dl C:\pwsh C:\py C:\kt'
    put "$vm/dl/git-setup.exe" "$vm/dl/pwsh.zip" "$vm/dl/python.zip" "$here/desktop.ps1" C:/dl/
    LIMIT=300 run 'C:\dl\git-setup.exe /VERYSILENT /NORESTART /SUPPRESSMSGBOXES & tar -xf C:\dl\pwsh.zip -C C:\pwsh & tar -xf C:\dl\python.zip -C C:\py & copy C:\py\python.exe C:\py\python3.exe >nul'
    # ssh gives the new PATH only after a restart of its service.
    run "powershell -NoProfile -Command \"[Environment]::SetEnvironmentVariable('Path', [Environment]::GetEnvironmentVariable('Path','Machine') + ';C:\\pwsh', 'Machine'); Restart-Service sshd\"" || true
    sleep 3
    run 'git config --global user.name tester & git config --global user.email tester@example.com & git --version & pwsh --version & C:\py\python3.exe --version'
}

shaders() {
    local source
    source=$(cargo metadata --format-version 1 --manifest-path "$repo/Cargo.toml" |
        python3 -c 'import json,os,sys; print(next(os.path.dirname(p["manifest_path"]) for p in json.load(sys.stdin)["packages"] if p["name"] == "gpui_renderer_d3d11"))')
    run 'if not exist C:\hlsl mkdir C:\hlsl'
    put "$source"/src/*.hlsl "$here/shaders.ps1" C:/hlsl/
    run 'pwsh -NoProfile -File C:\hlsl\shaders.ps1'
    mkdir -p "$vm/shaders"
    get 'C:/hlsl/out/*.cso' "$vm/shaders/"
}

xwin() {
    [ -x "$vm/tools/bin/cargo-xwin" ] || cargo install --quiet --locked --root "$vm/tools" cargo-xwin
    [ -d "$vm/shaders" ] || { echo "run first: $0 shaders"; return 1; }
    # A debug build reads the icons from the disk of this computer. The three options put them in the binary.
    (cd "$repo" && PATH="$vm/tools/bin:$PATH" XWIN_ACCEPT_LICENSE=1 CARGO_TARGET_DIR=$vm/target GPUI_SHADERS_DIR=$vm/shaders \
        CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 nice cargo xwin "$@" --target x86_64-pc-windows-msvc \
        --config profile.dev.package.gpui-kit-assets.debug-assertions=false \
        --config profile.dev.package.rust-embed.debug-assertions=false \
        --config profile.dev.package.rust-embed-utils.debug-assertions=false)
}

build() {
    xwin test --no-run --workspace > "$vm/build.log" 2>&1 || { grep -A8 '^error' "$vm/build.log"; return 1; }
    echo "build: ok"
}

# Runs the lines of the standard input on the desktop, as the command file and the task `$1`.
desktop() {
    sed 's/$/\r/' > "$vm/$1.cmd"
    put "$vm/$1.cmd" "$here/desktop.ps1" C:/dl/
    run "pwsh -NoProfile -File C:\\dl\\desktop.ps1 $1"
}

gui() {
    run 'taskkill /F /IM kartaro.exe' >/dev/null 2>&1 || true
    put "$exe" C:/kartaro.exe
    printf '%s\n' 'set KARTARO_HOME=C:\kt' 'C:\kartaro.exe --timing > C:\kt\gui.log 2>&1' | desktop gui
    sleep 6
    run 'type C:\kt\gui.log'
}

shots() {
    xwin build -p kartaro --features screenshot > "$vm/build-shots.log" 2>&1 || { grep -A8 '^error' "$vm/build-shots.log"; return 1; }
    tar -C "$repo" -cf "$vm/src.tar" scripts/docs-shots.sh scripts/docs-team-seed.py crates/gui/assets/icon.png
    run 'rmdir /S /Q C:\src C:\shots C:\k-shots 2>nul & mkdir C:\src C:\shots'
    put "$exe" C:/shot.exe
    put "$vm/src.tar" C:/dl/src.tar
    run 'tar -xf C:\dl\src.tar -C C:\src & del C:\kt\shots.done 2>nul & exit 0'
    # The script stops at its last step, because the VM has no ImageMagick. The images are complete then.
    printf '%s\n' 'set KARTARO_HOME=C:/k-shots' 'set PATH=C:\py;%PATH%' 'set PYTHONUTF8=1' 'cd /d C:\src' \
        '"C:\Program Files\Git\bin\bash.exe" scripts/docs-shots.sh C:/shot.exe C:/shots > C:\kt\shots.log 2>&1' \
        'echo done > C:\kt\shots.done' | desktop shots
    for _ in $(seq 100); do run 'if exist C:\kt\shots.done echo done' | grep -q done && break; sleep 3; done
    run 'if not exist C:\kt\shots.done exit 1' || { echo "the images are not complete; look at C:\\kt\\shots.log"; return 1; }
    rm -rf "$vm/shots" && mkdir -p "$vm/shots"
    get 'C:/shots/*.png' "$vm/shots/"
    echo "$(find "$vm/shots" -name '*.png' | wc -l) images in $vm/shots"
}

stop() {
    is_on || { echo "the VM is off"; return; }
    run 'shutdown /s /t 0' || true
    for _ in $(seq 60); do is_on || { echo "the VM is off"; return; }; sleep 1; done
    echo "the VM is still on"
    return 1
}

command=${1:-help}
shift || true
case $command in
    create | start | tools | shaders | build | gui | shots | stop) "$command" ;;
    wait) wait_ready ;;
    test) cd "$repo" && python3 "$here/run_tests.py" "$@" ;;
    run | put | get | qmp) "$command" "$@" ;;
    delete) is_on && { echo "stop the VM first"; exit 1; }; rm -rf "$vm" && echo "deleted $vm" ;;
    *) echo "usage: $0 create|tools|shaders|build|test|gui|shots|start|wait|stop|delete|run CMD|put FILE... DEST|get SRC DEST|qmp ..." ;;
esac
