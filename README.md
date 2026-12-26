# ApfelTV

Mirror the screen to an Apple TV and control it from GNOME Quick Settings.

- **Mirroring:** pick a receiver in the ApfelTV menu. The first time, enter the code shown on the TV.
- **Remote:** the keypad button next to an Apple TV opens a remote for mouse and keyboard. It is
  paired separately, once per Apple TV.
- **Command line:** `apfeltv devices`, `apfeltv mirror NAME`, `apfeltv key NAME up select`.

## Parts

| Part | What it does |
|---|---|
| `gnome-extension/` | Quick Settings menu, code dialog, and remote |
| `apfeltvd` (Rust) | Daemon on `$XDG_RUNTIME_DIR/apfeltv.sock`, one JSON request and reply per connection. Speaks the Companion protocol for the remote |
| `doubletake` (Go) | AirPlay mirroring backend, started by `apfeltvd`. To be replaced by Rust behind the same JSON protocol |

The extension starts `apfeltv.service` when the menu opens and stops it when idle, because the
backend browses mDNS continuously.

## Install

`./install.sh` builds everything in Podman. After changing only the extension, run
`./install-extension.sh`.

Requires Podman for building, and at run time `avahi-tools`, PipeWire, and GStreamer (hardware
encoding needs VA-API). Developed on Fedora 45 with GNOME 51 and an Apple TV 4K on tvOS 27.

### Network

The Apple TV must be on the same network, and the network must not isolate its clients from each
other. The firewall must allow mDNS and UDP 60000-60010 in. With firewalld:

```sh
sudo firewall-cmd --permanent --add-service=mdns --add-port=60000-60010/udp
sudo firewall-cmd --reload
```

This opens the default zone. To open the ports only at home, add them to a separate zone and assign
that zone to your home Wi-Fi with `nmcli connection modify NAME connection.zone ZONE`.

## Test

- `tests/run.sh PYATV_CHECKOUT`: unit tests plus pairing and keys against pyatv's fake Apple TV.
- `tests/shell_smoke.sh OUTPUT_DIR`: the extension in a headless GNOME Shell, with screenshots.

## Files

- `~/.config/apfeltv/remote.json`: remote pairings
- `~/.config/doubletake/credentials.json`: mirroring pairings

## License

LGPL-3.0-or-later, see [LICENSE](LICENSE) and [COPYING.GPL](COPYING.GPL).

Mirroring is done by [doubletake](https://github.com/omarroth/doubletake) (LGPL-3.0-or-later),
which `install.sh` downloads and patches. The Companion protocol was implemented after
[pyatv](https://github.com/postlund/pyatv), see [THIRD_PARTY.md](THIRD_PARTY.md).

ApfelTV is not affiliated with or endorsed by Apple. Apple TV, AirPlay, and tvOS are trademarks of
Apple Inc. The protocols are undocumented, so a tvOS update can break it.
