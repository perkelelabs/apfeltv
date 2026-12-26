#!/bin/bash
# Drive the extension in a throwaway headless GNOME Shell against the mock daemon.
# Usage: tests/shell_smoke.sh OUTPUT_DIR   (writes screenshots and shell.log there)
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
out=$(realpath "$1")
tmp=$(mktemp -d)
export XDG_RUNTIME_DIR=$tmp/run XDG_DATA_HOME=$tmp/data XDG_CONFIG_HOME=$tmp/config \
    XDG_CACHE_HOME=$tmp/cache XDG_STATE_HOME=$tmp/state GSETTINGS_BACKEND=keyfile
unset WAYLAND_DISPLAY DISPLAY
mkdir -p -m 700 "$XDG_RUNTIME_DIR" "$XDG_DATA_HOME/gnome-shell/extensions" "$XDG_CONFIG_HOME"
cp -r "$root"/gnome-extension/* "$XDG_DATA_HOME/gnome-shell/extensions/"
export OUT=$out ROOT=$root
timeout 60 dbus-run-session -- bash -c '
set -u
gsettings set org.gnome.shell enabled-extensions "[\"apfeltv@perkelelabs.com\"]"
gsettings set org.gnome.shell welcome-dialog-last-shown-version "999"
python3 -I "$ROOT/tests/mock_daemon.py" "$XDG_RUNTIME_DIR/apfeltv.sock" > "$OUT/requests.log" & mock=$!
gnome-shell --headless --unsafe-mode --no-x11 --virtual-monitor 1280x800 > "$OUT/shell.log" 2>&1 & shell=$!
js() { gdbus call --session --dest org.gnome.Shell --object-path /org/gnome/Shell --method org.gnome.Shell.Eval "$1"; }
shot() { gdbus call --session --dest org.gnome.Shell.Screenshot --object-path /org/gnome/Shell/Screenshot --method org.gnome.Shell.Screenshot.Screenshot false false "$OUT/$1.png" >/dev/null; }
for _ in $(seq 40); do js "1" 2>/dev/null | grep -q true && break; sleep 0.25; done
sleep 2
js "Main.overview.hide(); Main.extensionManager.lookup(\"apfeltv@perkelelabs.com\").state + \" \" + Main.extensionManager.lookup(\"apfeltv@perkelelabs.com\").error"
rt="Main.extensionManager.lookup(\"apfeltv@perkelelabs.com\").stateObj._runtime"
js "Main.panel.statusArea.quickSettings.menu.open(); 1"; sleep 1; shot 1-closed
js "$rt._indicator.toggle.emit(\"clicked\", 0); 1"; sleep 2; shot 2-menu
js "$rt._indicator.toggle._rows._getMenuItems()[0].activate(null); 1"; sleep 2; shot 3-code
js "$rt._dialog._entry.text = \"1234\"; $rt._dialog._entry.clutter_text.emit(\"activate\"); 1"; sleep 2
js "Main.panel.statusArea.quickSettings.menu.open(); $rt._indicator.toggle.menu.open(); 1"; sleep 2; shot 4-streaming
js "$rt._indicator.toggle.emit(\"clicked\", 0); 1"; sleep 2; shot 5-stopped
js "Main.panel.statusArea.quickSettings.menu.open(); $rt._indicator.toggle.menu.open(); 1"; sleep 1
js "$rt._indicator.toggle._rows._getMenuItems()[0].get_children().at(-1).emit(\"clicked\", 0); 1"; sleep 2; shot 6-pair
js "$rt._pairDialog._entry.text = \"1234\"; $rt._pairDialog._entry.clutter_text.emit(\"activate\"); 1"; sleep 2; shot 7-remote
js "globalThis._kbd = global.stage.get_context().get_backend().get_default_seat().create_virtual_device(imports.gi.Clutter.InputDeviceType.KEYBOARD_DEVICE); for (const k of [65362, 65293, 32, 65288]) { _kbd.notify_keyval(0, k, 1); _kbd.notify_keyval(0, k, 0); } 1"; sleep 1.5
js "for (const p of [1, 0]) _kbd.notify_keyval(0, 65307, p); 1"; sleep 1
js "JSON.stringify({remoteOpen: !!$rt._remoteDialog})"
js "JSON.stringify([$rt._view.active, $rt._indicator._icon.visible])"
kill $shell $mock; wait 2>/dev/null
' || echo "session exit $?"
echo "--- requests"; cat "$out/requests.log"
echo "--- extension log"; grep -iE "apfeltv|JS ERROR" -A6 "$out/shell.log" || echo clean
