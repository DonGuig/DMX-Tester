#!/bin/sh
# Builds and runs DMX Tester in one of the Parallels VMs (used by the VS Code
# launch configurations "DMX Tester on Windows VM / Ubuntu VM").
#
#   .vscode/vm/run.sh windows|ubuntu [debug|release]
#
# The working tree, uncommitted changes included, is copied from the shared
# home folder to a local folder in the VM (building over the share is slow and
# would mix build files with the Mac's), then the VM-side script builds the
# front end and the app, and runs it. Output appears here until the app's last
# window is closed. Stopping it from VS Code does not close the app in the VM;
# the next run does.
#
# VM names can be overridden with DMX_WINDOWS_VM and DMX_UBUNTU_VM.
set -eu

os=${1:?usage: run.sh windows|ubuntu [debug|release]}
profile=${2:-debug}
case $profile in debug | release) ;; *) echo "unknown profile: $profile" >&2; exit 2 ;; esac

repo=$(cd "$(dirname "$0")/../.." && pwd)
case $repo in
"$HOME"/*) rel=${repo#"$HOME"/} ;;
*) echo "the project must be inside your home folder, which the VMs share" >&2; exit 1 ;;
esac

case $os in
windows)
  vm=${DMX_WINDOWS_VM:-Windows 11}
  relwin=$(printf '%s' "$rel" | tr / '\\')
  echo "==> Copying the project to $vm"
  # The home folder is shared as Z:. Robocopy exit codes below 8 mean success.
  rc=0
  prlctl exec "$vm" --current-user cmd /c \
    "robocopy \"Z:\\$relwin\" \"%USERPROFILE%\\DMX-Tester-win\" /E /XD target .git node_modules .svelte-kit /NFL /NDL /NJH /NJS /NP" || rc=$?
  [ "$rc" -lt 8 ] || { echo "copy failed (robocopy exit code $rc)" >&2; exit 1; }
  prlctl exec "$vm" --current-user cmd /c "\"%USERPROFILE%\\DMX-Tester-win\\.vscode\\vm\\windows.cmd\" $profile"
  ;;
ubuntu)
  vm=${DMX_UBUNTU_VM:-Ubuntu 24.04.3 ARM64}
  echo "==> Copying the project to $vm"
  # The home folder is shared as /media/psf/Home.
  prlctl exec "$vm" --current-user \
    "rsync -a --delete --exclude=/target --exclude=/.git --exclude=node_modules --exclude=/gui/.svelte-kit '/media/psf/Home/$rel/' \"\$HOME/DMX-Tester-linux/\""
  prlctl exec "$vm" --current-user "bash -l \"\$HOME/DMX-Tester-linux/.vscode/vm/ubuntu.sh\" $profile"
  ;;
*)
  echo "unknown VM: $os (windows or ubuntu)" >&2
  exit 2
  ;;
esac
