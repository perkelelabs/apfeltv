#!/bin/bash
# Install and enable only the GNOME extension.
set -euo pipefail
cd "$(dirname "$0")"
uuid=apfeltv@perkelelabs.com
install -Dm644 "gnome-extension/$uuid"/* -t ~/.local/share/gnome-shell/extensions/"$uuid"
if gnome-extensions info "$uuid" >/dev/null 2>&1; then
    gnome-extensions disable "$uuid"
    gnome-extensions enable "$uuid"
else
    # GNOME Shell only finds new extensions at login, so enable it for then.
    python3 -I - "$uuid" <<'PY'
import ast, subprocess, sys
key = ["org.gnome.shell", "enabled-extensions"]
current = subprocess.check_output(["gsettings", "get", *key], text=True).strip()
enabled = ast.literal_eval(current.removeprefix("@as "))
if sys.argv[1] not in enabled:
    subprocess.check_call(["gsettings", "set", *key, str(enabled + [sys.argv[1]])])
PY
    echo "Log out and back in once to load the extension."
fi
