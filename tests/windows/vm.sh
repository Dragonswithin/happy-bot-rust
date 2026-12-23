#!/usr/bin/env bash
# Windows 11 test machine: create, copy, start, stop, reset and reach it.
#
# The machine is a libvirt session guest (qemu:///session), so it needs no
# system service, bridge or firewall rule and never starts on its own. It holds
# no real account or data. Everything specific to one computer (disk, clean
# copy, SSH key, generated password) lives in one private folder outside the
# repository: $HAPPY_BOT_WINDOWS_VM, by default
# ${XDG_DATA_HOME:-~/.local/share}/happy-bot-win11. A symbolic link there may
# point at a larger drive. HAPPY_BOT_WINDOWS_MACHINE=NAME names a second machine
# beside it, happy-bot-win11-NAME, with a folder of its own. `clone` makes it from the
# clean copy of the first, so that one can be used by a person while the other is
# reset by checks. It needs its own HAPPY_BOT_WINDOWS_SSH_PORT as well.
#
# Windows installs unattended from an ISO the tester downloaded and whose
# licence the tester accepted. `create` takes the Enterprise evaluation of the
# Microsoft Evaluation Center (90 days) or, with `pro`, the ISO of Microsoft's
# Windows 11 download page. That one holds every retail edition; Pro is
# installed without a purchased key and stays unactivated, which hides only the
# personalization pages of Settings.
# autounattend.xml creates the accounts `setup` (administrator, maintenance
# only) and `tester` (standard user, logged in automatically, runs every test).
# prepare.ps1 then enables OpenSSH and switches the machine off, and `create`
# keeps that state as the clean copy which `reset` restores.
#
# A login over SSH has no screen and no sound. `desktop` runs a command in the
# desktop session of `tester` instead (desktop.ps1). Sound comes out of `view`, and
# only while that is open can the machine hear the microphone of this computer.
#
# The machine has two virtio displays. Until `graphics` has installed their driver,
# Windows shows one picture of one size on the first and cannot sleep. The driver is
# in virtio-win.iso of the Fedora project. Windows checks its signature.
#
# Network: this script runs passt itself because libvirt's passt interface maps
# the guest's gateway to the host's loopback, where private services listen.
# `--no-map-gw` removes that path; only name lookups are forwarded, to the
# host's own resolver. The only way in is SSH on 127.0.0.1:$PORT.
#
# Usage: tests/windows/vm.sh COMMAND
#   create ISO SHA256 [pro]  install Windows, then keep a clean copy
#   clone FOLDER           make this machine from the clean copy of another one
#   start | stop | status  run it, shut it down, show its state
#   ssh USER [COMMAND...]  run PowerShell as `setup` or `tester`
#   desktop COMMAND...     run PowerShell on the visible desktop of `tester`
#   copy SOURCE USER:PATH  copy files in (or USER:PATH DESTINATION out)
#   update                 install Windows' updates, with every restart they need
#   programs               install Git, Python and Node for the checks, and restart
#   graphics ISO           install the display driver of virtio-win, and restart
#   view | screenshot FILE open the screen, or save it as PNG
#   keep                   make the current state (switched off) the clean copy
#   reset                  return to the clean copy
#   remove --yes           delete the machine and its folder's contents
set -euo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
NAME=happy-bot-win11${HAPPY_BOT_WINDOWS_MACHINE:+-$HAPPY_BOT_WINDOWS_MACHINE}
PORT=${HAPPY_BOT_WINDOWS_SSH_PORT:-22622}
VM=$(realpath -m "${HAPPY_BOT_WINDOWS_VM:-${XDG_DATA_HOME:-$HOME/.local/share}/$NAME}")
RUN=${XDG_RUNTIME_DIR:?a login session is required}/$NAME
FIRMWARE=/usr/share/edk2/x64
STATE=(disk.raw nvram.fd tpm)

die() { echo "vm.sh: $*" >&2; exit 1; }
hv() { virsh --quiet --connect qemu:///session "$@"; }
state() { hv domstate "$NAME" 2>/dev/null || echo "not created"; }
off() { [[ $(state) == "shut off" ]]; }
need_off() { off || die "switch the machine off first ($(state))"; }

wait_off() { # SECONDS
    local end=$((SECONDS + $1))
    until off; do
        ((SECONDS < end)) || return 1
        sleep 2
    done
}

network() {
    mkdir -p -m 700 "$RUN"
    rm -f "$RUN/net.sock"
    # One connection only: passt ends when the machine switches off.
    passt --quiet --one-off --socket "$RUN/net.sock" --no-map-gw \
        --dns-forward 169.254.1.1 --tcp-ports "127.0.0.1/$PORT:22" --udp-ports none
}

start() {
    off || die "the machine is $(state)"
    network
    hv start "$NAME" "$@"
}

stop() { # SECONDS
    ! off || return 0
    if [[ $(hv domstate "$NAME" --reason) == *wakeup* ]]; then
        # After a sleep, Windows no longer notices the machine's power button.
        ssh "${options[@]}" -p "$PORT" setup@127.0.0.1 "shutdown /s /t 0"
    else
        hv shutdown "$NAME"
    fi
    wait_off "$1" || die "Windows is still shutting down"
}

options=(-i "$VM/key" -o IdentitiesOnly=yes -o BatchMode=yes -o ConnectTimeout=5
    -o StrictHostKeyChecking=accept-new -o UserKnownHostsFile="$VM/known_hosts" -o LogLevel=ERROR)

wait_ssh() { # SECONDS
    local end=$((SECONDS + $1))
    until ssh "${options[@]}" -p "$PORT" tester@127.0.0.1 exit 2>/dev/null; do
        ((SECONDS < end)) || die "Windows did not answer in time"
        sleep 2
    done
}

helper() { # SCRIPT [ARGUMENTS...], as the administrator
    local place="C:/ProgramData/HappyBotTest/$1"
    scp "${options[@]}" -q -P "$PORT" "$HERE/$1" "setup@127.0.0.1:$place"
    ssh "${options[@]}" -p "$PORT" setup@127.0.0.1 \
        "powershell -NoProfile -ExecutionPolicy Bypass -File $place ${*:2}; exit \$LASTEXITCODE"
}

update() {
    local code
    for _ in {1..8}; do
        code=0
        helper update.ps1 || code=$?
        case $code in
        0) return ;;
        # Windows finishes updates while it shuts down and starts.
        3) stop 1800; start; wait_ssh 1800 ;;
        4) ;;
        # ssh's own code: Windows restarted once more by itself to finish them.
        255) sleep 20; wait_ssh 1800 ;;
        *) die "Windows could not install its updates" ;;
        esac
    done
    die "Windows still offers updates after eight rounds"
}

graphics() { # ISO
    local iso files place=C:/ProgramData/HappyBotTest/graphics
    iso=$(realpath -e "$1")
    files=$(mktemp -d)
    # The files for Windows 11 may be links to those of Windows Server 2025.
    bsdtar -xf "$iso" -C "$files" viogpudo/2k25/amd64 viogpudo/w11/amd64
    ssh "${options[@]}" -p "$PORT" setup@127.0.0.1 \
        "Remove-Item -Recurse -Force $place -ErrorAction Ignore; exit 0"
    scp "${options[@]}" -q -r -P "$PORT" "$files/viogpudo/w11/amd64" "setup@127.0.0.1:$place"
    # The ISO marks its folders as read-only.
    chmod -R u+w "$files"; rm -rf "$files"
    # 3010: the driver works after a restart.
    ssh "${options[@]}" -p "$PORT" setup@127.0.0.1 \
        "pnputil /add-driver $place/viogpudo.inf /install; if (\$LASTEXITCODE -notin 0, 3010) { exit 1 }; exit 0"
}

remote() { # USER:PATH or a local path
    case $1 in setup:* | tester:*) echo "${1%%:*}@127.0.0.1:${1#*:}" ;; *) echo "$1" ;; esac
}

domain() { # ISO or empty
    local cdrom=""
    if [[ -n $1 ]]; then
        cdrom="
    <disk type='file' device='cdrom'><source file='$1'/><target dev='sda' bus='sata'/><readonly/><boot order='2'/></disk>
    <disk type='file' device='cdrom'><source file='$VM/answers.iso'/><target dev='sdb' bus='sata'/><readonly/></disk>"
    fi
    cat <<XML
<domain type='kvm' xmlns:qemu='http://libvirt.org/schemas/domain/qemu/1.0'>
  <name>$NAME</name>
  <description>Windows 11 for Happy Bot tests. Start it with tests/windows/vm.sh.</description>
  <memory unit='GiB'>16</memory>
  <vcpu>8</vcpu>
  <os>
    <type arch='x86_64' machine='q35'>hvm</type>
    <loader readonly='yes' secure='yes' type='pflash'>$FIRMWARE/OVMF_CODE.secboot.4m.fd</loader>
    <nvram template='$FIRMWARE/OVMF_VARS.4m.fd'>$VM/nvram.fd</nvram>
  </os>
  <features>
    <acpi/><apic/><smm state='on'/>
    <hyperv><relaxed state='on'/><vapic state='on'/><spinlocks state='on' retries='8191'/><runtime state='on'/><frequencies state='on'/></hyperv>
  </features>
  <cpu mode='host-passthrough'><topology sockets='1' cores='8' threads='1'/><feature policy='disable' name='svm'/></cpu>
  <clock offset='utc'><timer name='hypervclock' present='yes'/><timer name='rtc' tickpolicy='catchup'/><timer name='hpet' present='no'/></clock>
  <on_reboot>restart</on_reboot>
  <devices>
    <disk type='file' device='disk'><driver name='qemu' type='raw' cache='none' io='native' discard='unmap'/><source file='$VM/disk.raw'/><target dev='nvme0n1' bus='nvme'/><serial>happybot</serial><boot order='1'/></disk>$cdrom
    <tpm model='tpm-crb'><backend type='emulator' version='2.0'><source type='dir' path='$VM/tpm'/></backend></tpm>
    <graphics type='spice'><listen type='none'/></graphics>
    <sound model='ich9'><codec type='duplex'/></sound>
    <video><model type='virtio' heads='1' primary='yes'/></video>
    <video><model type='virtio' heads='1'/></video>
    <input type='tablet' bus='usb'/>
    <memballoon model='none'/>
  </devices>
  <qemu:commandline>
    <qemu:arg value='-netdev'/><qemu:arg value='stream,id=guest,server=off,addr.type=unix,addr.path=$RUN/net.sock'/>
    <qemu:arg value='-device'/><qemu:arg value='e1000e,netdev=guest,mac=52:54:00:68:62:31,bus=pcie.0,addr=0x10'/>
  </qemu:commandline>
</domain>
XML
}

# Microsoft's published installation key for Pro. Setup needs one to choose
# among the editions of a retail ISO; it activates nothing.
PRO_KEY=VK7JG-NPHTM-C97JM-9MPGT-3V66T

answers() { # EDITION
    local password image="" key=""
    case $1 in
    evaluation) image='<InstallFrom><MetaData wcm:action="add"><Key>/IMAGE/INDEX</Key><Value>1</Value></MetaData></InstallFrom>' ;;
    pro) key="<ProductKey><Key>$PRO_KEY</Key><WillShowUI>OnError</WillShowUI></ProductKey>" ;;
    esac
    password=$(tr -dc 'A-HJ-NP-Za-km-z2-9' </dev/urandom | head -c 24 || true)
    (umask 077 && printf '%s\n' "$password" >"$VM/password")
    [[ -f $VM/key ]] || ssh-keygen -q -t ed25519 -N '' -C "$NAME" -f "$VM/key"
    local tree
    tree=$(mktemp -d "$VM/answers.XXXX")
    sed -e "s/@PASSWORD@/$password/g" -e "s|@IMAGE@|$image|" -e "s|@KEY@|$key|" \
        "$HERE/autounattend.xml" >"$tree/autounattend.xml"
    cp "$HERE/prepare.ps1" "$tree/"
    cp "$VM/key.pub" "$tree/key.pub"
    printf '%s' "$password" >"$tree/password.txt"
    rm -f "$VM/answers.iso"
    (umask 077 && xorriso -as mkisofs -quiet -J -r -V ANSWERS -o "$VM/answers.iso" "$tree")
    rm -r "$tree"
}

keep() {
    need_off
    rm -rf "$VM/clean.new"
    mkdir -m 700 "$VM/clean.new"
    # The parts belong together: BitLocker and Windows Hello bind to the TPM.
    (cd "$VM" && cp -a --reflink=auto --sparse=always "${STATE[@]}" clean.new/)
    rm -rf "$VM/clean"
    mv "$VM/clean.new" "$VM/clean"
}

own_folder() {
    [[ $(state) == "not created" ]] || die "it already exists; use remove --yes first"
    mkdir -p -m 700 "$VM"
    [[ -z $(ls -A "$VM") ]] || die "$VM is not empty"
    # Copy-on-write fragments a disk image on Btrfs. Other filesystems refuse this.
    chattr +C "$VM" 2>/dev/null || true
}

reset() {
    need_off
    [[ -d $VM/clean ]] || die "there is no clean copy"
    for part in "${STATE[@]}"; do
        rm -rf "${VM:?}/$part"
        cp -a --reflink=auto --sparse=always "$VM/clean/$part" "$VM/$part"
    done
}

clone() { # FOLDER
    local from
    from=$(realpath -e "$1")
    [[ -d $from/clean ]] || die "$from has no clean copy"
    own_folder
    cp -a --reflink=auto --sparse=always "$from"/{clean,key,key.pub,password} "$VM/"
    domain "" >"$VM/domain.xml"
    hv define "$VM/domain.xml" --validate
    reset
}

create() { # ISO SHA256 EDITION
    [[ $3 == evaluation || $3 == pro ]] || die "the edition is 'pro' or left out, not '$3'"
    local iso
    iso=$(realpath -e "$1")
    echo "Checking the download..."
    [[ $(sha256sum "$iso" | cut -d' ' -f1) == "${2,,}" ]] || die "the ISO does not match this SHA-256"
    own_folder
    mkdir -m 700 "$VM/tpm"
    truncate -s 100G "$VM/disk.raw"
    answers "$3"
    domain "$iso" >"$VM/domain.xml"
    hv define "$VM/domain.xml" --validate
    start
    # The installer's boot loader waits a few seconds for a key.
    for _ in {1..12}; do
        sleep 1
        hv send-key "$NAME" KEY_ENTER >/dev/null
    done
    echo "Installing Windows. It switches off by itself when it is ready."
    wait_off "${HAPPY_BOT_WINDOWS_INSTALL_SECONDS:-3600}" || die "Windows is still installing; look with: vm.sh view"
    domain "" >"$VM/domain.xml"
    hv undefine "$NAME" --keep-nvram --keep-tpm
    hv define "$VM/domain.xml" --validate
    rm -f "$VM/answers.iso"
    keep
    echo "Ready. The clean copy is kept."
}

case ${1:-} in
create) [[ $# == 3 || $# == 4 ]] || die "usage: create ISO SHA256 [pro]"; create "$2" "$3" "${4:-evaluation}" ;;
clone) [[ $# == 2 ]] || die "usage: clone FOLDER"; clone "$2" ;;
start) start; wait_ssh 180 ;;
stop) stop 120 ;;
status) echo "$NAME: $(state)"; [[ ! -e $VM ]] || du -sh "$VM" ;;
ssh) [[ $# -ge 2 ]] || die "usage: ssh USER [COMMAND...]"; exec ssh "${options[@]}" -p "$PORT" "$2@127.0.0.1" "${@:3}" ;;
desktop) [[ $# -ge 2 ]] || die "usage: desktop COMMAND..."
    helper desktop.ps1 "$(printf '%s' "${*:2}" | iconv -t UTF-16LE | base64 -w0)" ;;
update) update ;;
programs) helper programs.ps1; stop 300; start; wait_ssh 180 ;;
graphics) [[ $# == 2 ]] || die "usage: graphics ISO"; graphics "$2"; stop 300; start; wait_ssh 180 ;;
copy) [[ $# == 3 ]] || die "usage: copy SOURCE DESTINATION"
    exec scp "${options[@]}" -q -r -P "$PORT" "$(remote "$2")" "$(remote "$3")" ;;
view) exec virt-viewer --connect qemu:///session --attach "$NAME" ;;
screenshot) hv screenshot "$NAME" "${2:?file}" >/dev/null ;;
keep) keep ;;
reset) reset ;;
remove)
    [[ ${2:-} == --yes ]] || die "this deletes the machine; add --yes"
    off || hv destroy "$NAME" || true
    hv undefine "$NAME" --nvram --tpm 2>/dev/null || true
    # Only what this script made, so a mistaken folder loses nothing else.
    for part in "${STATE[@]}" clean clean.new answers.iso domain.xml key key.pub known_hosts password; do
        rm -rf "${VM:?}/$part"
    done
    ;;
*) sed -n '/^# Usage/,/^set/{/^#/s/^# \{0,1\}//p}' "${BASH_SOURCE[0]}"; exit 2 ;;
esac
