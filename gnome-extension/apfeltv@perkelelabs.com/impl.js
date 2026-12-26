import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import St from 'gi://St';

import * as Dialog from 'resource:///org/gnome/shell/ui/dialog.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as ModalDialog from 'resource:///org/gnome/shell/ui/modalDialog.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';
import * as QuickSettings from 'resource:///org/gnome/shell/ui/quickSettings.js';

// Reuse our own cache-busting query so model.js reloads together with this file.
const {remoteKey, viewModel} = await import(`./model.js?${import.meta.url.split('?')[1] ?? ''}`);

const SUFFIX = `${Date.now()}_${Math.floor(Math.random() * 1e6)}`;
const ICON = 'video-display-symbolic';
const UNIT = 'apfeltv.service';
// Clutter has constants but no reverse lookup from keysym to name.
const KEY_NAMES = new Map([
    'Up', 'Down', 'Left', 'Right', 'Return', 'KP_Enter', 'BackSpace', 'space', 'h',
    'plus', 'KP_Add', 'minus', 'KP_Subtract',
].map(name => [Clutter[`KEY_${name}`], name]));
const POLL_SECONDS = 1;
// The daemon browses mDNS nonstop, so stop it soon after the last use.
const IDLE_STOP_SECONDS = 30;

function request(payload, cancellable) {
    const path = GLib.build_filenamev([GLib.get_user_runtime_dir(), 'apfeltv.sock']);
    return new Promise((resolve, reject) => {
        const client = new Gio.SocketClient({timeout: 20});
        client.connect_async(Gio.UnixSocketAddress.new(path), cancellable, (_c, res) => {
            try {
                const conn = client.connect_finish(res);
                const bytes = new TextEncoder().encode(`${JSON.stringify(payload)}\n`);
                conn.get_output_stream().write_all_async(
                    bytes, GLib.PRIORITY_DEFAULT, cancellable, (out, writeRes) => {
                        try {
                            out.write_all_finish(writeRes);
                            const input = new Gio.DataInputStream({base_stream: conn.get_input_stream()});
                            input.read_line_async(GLib.PRIORITY_DEFAULT, cancellable, (_i, readRes) => {
                                try {
                                    const [line] = input.read_line_finish_utf8(readRes);
                                    conn.close(null);
                                    resolve(JSON.parse(line));
                                } catch (err) {
                                    reject(err);
                                }
                            });
                        } catch (err) {
                            reject(err);
                        }
                    });
            } catch (err) {
                reject(err);
            }
        });
    });
}

function controlUnit(method) {
    return new Promise(resolve => {
        Gio.DBus.session.call(
            'org.freedesktop.systemd1', '/org/freedesktop/systemd1',
            'org.freedesktop.systemd1.Manager', method,
            new GLib.Variant('(ss)', [UNIT, 'replace']), null,
            Gio.DBusCallFlags.NONE, 5000, null, (conn, res) => {
                try {
                    conn.call_finish(res);
                } catch (err) {
                    console.warn(`apfeltv: ${method} failed: ${err.message}`);
                }
                resolve();
            });
    });
}

const CodeDialog = GObject.registerClass(
    {GTypeName: `ApfelTVCodeDialog_${SUFFIX}`},
    class CodeDialog extends ModalDialog.ModalDialog {
        _init(prompt, onSubmit, onCancel) {
            super._init({destroyOnClose: true});
            const isPin = prompt.kind === 'pin';
            const content = new Dialog.MessageDialogContent({
                title: `Connect to ${prompt.name}`,
                description: isPin
                    ? 'Enter the code shown on the TV.'
                    : 'Enter the AirPlay password of the receiver.',
            });
            this.contentLayout.add_child(content);

            const entryClass = isPin ? St.Entry : St.PasswordEntry;
            this._entry = new entryClass({
                can_focus: true,
                x_align: Clutter.ActorAlign.CENTER,
                style: 'width: 12em;',
            });
            if (isPin)
                this._entry.clutter_text.input_purpose = Clutter.InputContentPurpose.PIN;
            content.add_child(this._entry);
            this.setInitialKeyFocus(this._entry);

            const submit = () => {
                const code = this._entry.text.trim();
                if (!code)
                    return;
                this.close();
                onSubmit(code);
            };
            this._entry.clutter_text.connect('activate', submit);
            this.setButtons([
                {
                    label: 'Cancel',
                    key: Clutter.KEY_Escape,
                    action: () => {
                        this.close();
                        onCancel();
                    },
                },
                {label: 'Connect', action: submit},
            ]);
        }
    });

// Key repeat can outrun the receiver; drop presses instead of queueing them up.
const MAX_PENDING_KEYS = 3;

const RemoteDialog = GObject.registerClass(
    {GTypeName: `ApfelTVRemoteDialog_${SUFFIX}`},
    class RemoteDialog extends ModalDialog.ModalDialog {
        _init(name, onKey) {
            super._init({destroyOnClose: true});
            this._onKey = onKey;

            const box = new St.BoxLayout({
                orientation: Clutter.Orientation.VERTICAL,
                style_class: 'apfeltv-remote',
                x_align: Clutter.ActorAlign.CENTER,
            });
            box.add_child(new St.Label({
                text: name,
                style_class: 'apfeltv-remote-title',
                x_align: Clutter.ActorAlign.CENTER,
            }));

            const layout = new Clutter.GridLayout({column_spacing: 8, row_spacing: 8});
            const pad = new St.Widget({
                layout_manager: layout,
                x_align: Clutter.ActorAlign.CENTER,
            });
            layout.attach(this._button('up', 'go-up-symbolic', 'Up'), 1, 0, 1, 1);
            layout.attach(this._button('left', 'go-previous-symbolic', 'Left'), 0, 1, 1, 1);
            layout.attach(this._button('select', 'media-record-symbolic', 'Select'), 1, 1, 1, 1);
            layout.attach(this._button('right', 'go-next-symbolic', 'Right'), 2, 1, 1, 1);
            layout.attach(this._button('down', 'go-down-symbolic', 'Down'), 1, 2, 1, 1);
            box.add_child(pad);

            const row = new St.BoxLayout({
                style_class: 'apfeltv-remote-row',
                x_align: Clutter.ActorAlign.CENTER,
            });
            row.add_child(this._button('menu', 'edit-undo-symbolic', 'Back'));
            row.add_child(this._button('home', 'go-home-symbolic', 'Home'));
            row.add_child(this._button('play_pause', 'media-playback-start-symbolic', 'Play or pause'));
            row.add_child(this._button('volume_down', 'audio-volume-low-symbolic', 'Volume down'));
            row.add_child(this._button('volume_up', 'audio-volume-high-symbolic', 'Volume up'));
            box.add_child(row);

            box.add_child(new St.Label({
                text: 'Arrows and Enter to navigate, Backspace to go back\nSpace to play or pause, H for home, + and - for volume',
                style_class: 'apfeltv-remote-hint',
                x_align: Clutter.ActorAlign.CENTER,
            }));
            this.contentLayout.add_child(box);
            this.setButtons([
                {label: 'Close', key: Clutter.KEY_Escape, action: () => this.close()},
            ]);
        }

        _button(key, iconName, accessibleName) {
            // Not focusable: the arrow keys belong to the TV, not to focus navigation.
            const button = new St.Button({
                style_class: 'button apfeltv-remote-button',
                accessible_name: accessibleName,
                can_focus: false,
                child: new St.Icon({icon_name: iconName, icon_size: 24}),
            });
            button.connect('clicked', () => this._onKey(key));
            return button;
        }

        // Runs before the focused button, which would otherwise swallow Enter and Space.
        vfunc_captured_event(event) {
            if (event.type() === Clutter.EventType.KEY_PRESS) {
                const key = remoteKey(KEY_NAMES.get(event.get_key_symbol()));
                if (key) {
                    this._onKey(key);
                    return Clutter.EVENT_STOP;
                }
            }
            return Clutter.EVENT_PROPAGATE;
        }
    });

const Toggle = GObject.registerClass(
    {GTypeName: `ApfelTVToggle_${SUFFIX}`},
    class Toggle extends QuickSettings.QuickMenuToggle {
        _init(runtime) {
            super._init({title: 'ApfelTV', iconName: ICON, toggleMode: false});
            this._runtime = runtime;
            this._rowsKey = null;
            this.menu.setHeader(ICON, 'ApfelTV', 'Mirror the screen');

            this._rows = new PopupMenu.PopupMenuSection();
            this.menu.addMenuItem(this._rows);
            this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
            this._stopItem = this.menu.addAction('Stop Mirroring', () => runtime.disconnect());

            // There is no obvious default receiver, so "on" means picking one from the menu.
            this.connect('clicked', () => {
                if (this.checked)
                    runtime.disconnect();
                else
                    this.menu.open();
            });
            this.menu.connect('open-state-changed', (_m, open) => runtime.setMenuOpen(open));
        }

        sync(view, searching) {
            this.checked = view.active;
            this.subtitle = view.subtitle;
            this._stopItem.visible = view.active;

            // Rebuild only on real changes so hover and keyboard focus survive polling.
            const key = JSON.stringify([view.rows, searching]);
            if (key === this._rowsKey)
                return;
            this._rowsKey = key;
            this._rows.removeAll();
            if (view.rows.length === 0) {
                this._rows.addMenuItem(new PopupMenu.PopupMenuItem(
                    searching ? 'Searching...' : 'No receivers found', {reactive: false}));
            }
            for (const row of view.rows) {
                const item = new PopupMenu.PopupMenuItem(row.label);
                const on = row.state !== 'idle';
                item.setOrnament(on ? PopupMenu.Ornament.CHECK : PopupMenu.Ornament.NONE);
                item.connect('activate', () => {
                    if (on)
                        this._runtime.disconnect(row.ip);
                    else
                        this._runtime.connectTo(row);
                });
                if (row.remote) {
                    const button = new St.Button({
                        style_class: 'icon-button apfeltv-row-button',
                        accessible_name: `Remote for ${row.name}`,
                        can_focus: true,
                        x_expand: true,
                        x_align: Clutter.ActorAlign.END,
                        child: new St.Icon({icon_name: 'input-dialpad-symbolic', icon_size: 16}),
                    });
                    button.connect('clicked', () => this._runtime.openRemote(row));
                    item.add_child(button);
                }
                this._rows.addMenuItem(item);
            }
        }
    });

const Indicator = GObject.registerClass(
    {GTypeName: `ApfelTVIndicator_${SUFFIX}`},
    class Indicator extends QuickSettings.SystemIndicator {
        _init(runtime) {
            super._init();
            this._icon = this._addIndicator();
            this._icon.icon_name = ICON;
            this._icon.visible = false;
            this.toggle = new Toggle(runtime);
            this.quickSettingsItems.push(this.toggle);
        }

        sync(view, searching) {
            this._icon.visible = view.streaming;
            this.toggle.sync(view, searching);
        }

        destroy() {
            this.quickSettingsItems.forEach(item => item.destroy());
            super.destroy();
        }
    });

export class ApfelTVRuntime {
    enable() {
        this._cancellable = new Gio.Cancellable();
        this._menuOpen = false;
        this._openedAt = 0;
        this._lastUse = GLib.get_monotonic_time();
        this._devices = [];
        this._view = viewModel(null, []);
        this._daemonUp = false;
        this._lastError = '';
        this._pendingKeys = 0;
        this._keyQueue = Promise.resolve();
        this._indicator = new Indicator(this);
        Main.panel.statusArea.quickSettings.addExternalIndicator(this._indicator);
        this._sync();
        // Pick up a stream that outlived a screen lock, which disables extensions.
        this._startPolling();
    }

    disable() {
        this._stopPolling();
        this._cancellable.cancel();
        this._cancellable = null;
        this._dialog?.close();
        this._dialog = null;
        this._pairDialog?.close();
        this._remoteDialog?.close();
        this._indicator.destroy();
        this._indicator = null;
        // Mirroring survives the lock screen; an idle daemon does not.
        if (this._daemonUp && !this._view.active)
            controlUnit('StopUnit');
    }

    setMenuOpen(open) {
        this._menuOpen = open;
        this._lastUse = GLib.get_monotonic_time();
        if (!open || !this._cancellable)
            return;
        this._openedAt = this._lastUse;
        this._sync();
        this._ensureDaemon();
    }

    async connectTo(row) {
        this._lastUse = GLib.get_monotonic_time();
        this._lastError = '';
        // The screen share dialog appears next and must not sit behind our menu.
        Main.panel.closeQuickSettings();
        await this._command({cmd: 'connect', target: row.ip, device_id: row.deviceId});
    }

    async disconnect(ip) {
        await this._command(ip ? {cmd: 'disconnect', target: ip} : {cmd: 'disconnect'});
    }

    async openRemote(row) {
        Main.panel.closeQuickSettings();
        const reply = await this._remote({cmd: 'remote_open', target: row.ip});
        if (reply?.ok)
            this._showRemote(row);
        else if (reply?.needs_pairing)
            await this._pairRemote(row);
        else if (reply)
            Main.notify('ApfelTV', reply.error);
    }

    async _pairRemote(row) {
        const started = await this._remote({cmd: 'remote_pair', target: row.ip});
        if (!started?.ok) {
            if (started)
                Main.notify('ApfelTV', started.error);
            return;
        }
        this._pairDialog = new CodeDialog(
            {kind: 'pin', name: row.name},
            async code => {
                const reply = await this._remote({cmd: 'remote_pair', target: row.ip, pin: code});
                if (reply?.ok)
                    await this.openRemote(row);
                else if (reply)
                    Main.notify('ApfelTV', `Pairing failed: ${reply.error}`);
            },
            () => this._remote({cmd: 'remote_cancel', target: row.ip}));
        this._pairDialog.connect('destroy', () => (this._pairDialog = null));
        this._pairDialog.open();
    }

    _showRemote(row) {
        this._remoteDialog?.close();
        const dialog = new RemoteDialog(row.name, key => this._sendKey(row, key));
        this._remoteDialog = dialog;
        dialog.connect('destroy', () => {
            this._lastUse = GLib.get_monotonic_time();
            if (this._remoteDialog === dialog)
                this._remoteDialog = null;
        });
        dialog.open();
    }

    _sendKey(row, key) {
        if (this._pendingKeys >= MAX_PENDING_KEYS)
            return;
        this._pendingKeys++;
        // One at a time, so that presses arrive in order.
        this._keyQueue = this._keyQueue.then(async () => {
            const reply = await this._remote({cmd: 'remote_key', target: row.ip, key});
            this._pendingKeys--;
            if (reply && !reply.ok) {
                this._remoteDialog?.close();
                Main.notify('ApfelTV', reply.error);
            }
        });
    }

    /** Send a remote command. Returns null if the extension was disabled meanwhile. */
    async _remote(payload) {
        const cancellable = this._cancellable;
        if (!cancellable)
            return null;
        this._lastUse = GLib.get_monotonic_time();
        try {
            const reply = await request(payload, cancellable);
            return cancellable.is_cancelled() ? null : reply;
        } catch (err) {
            return cancellable.is_cancelled() ? null : {ok: false, error: err.message};
        }
    }

    async _ensureDaemon() {
        await controlUnit('StartUnit');
        if (this._cancellable)
            this._startPolling();
    }

    _startPolling() {
        if (this._pollId)
            return;
        this._pollId = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, POLL_SECONDS, () => {
            this._poll();
            return GLib.SOURCE_CONTINUE;
        });
        this._poll();
    }

    _stopPolling() {
        if (this._pollId)
            GLib.source_remove(this._pollId);
        this._pollId = 0;
    }

    async _command(payload) {
        const cancellable = this._cancellable;
        try {
            const reply = await request(payload, cancellable);
            if (!reply.ok)
                this._reportError(reply.error);
        } catch (err) {
            if (!cancellable.is_cancelled())
                this._reportError(err.message);
        }
        if (!cancellable.is_cancelled())
            this._poll();
    }

    async _poll() {
        if (this._polling)
            return;
        this._polling = true;
        const cancellable = this._cancellable;
        let status = null;
        try {
            status = await request({cmd: 'status'}, cancellable);
            this._devices = (await request({cmd: 'devices'}, cancellable)).devices ?? [];
        } catch (_err) {
            // Not running, or still starting.
        } finally {
            this._polling = false;
        }
        if (cancellable.is_cancelled())
            return;

        this._daemonUp = status !== null;
        if (!this._daemonUp)
            this._devices = [];
        this._view = viewModel(status, this._devices);
        this._sync();
        this._syncDialog();
        if (this._view.error)
            this._reportError(this._view.error);
        else
            this._lastError = '';

        const now = GLib.get_monotonic_time();
        if (this._menuOpen || this._view.active || this._remoteDialog || this._pairDialog)
            this._lastUse = now;
        else if (!this._daemonUp)
            this._stopPolling();
        else if (now - this._lastUse > IDLE_STOP_SECONDS * 1e6) {
            this._stopPolling();
            this._daemonUp = false;
            controlUnit('StopUnit');
        }
    }

    _sync() {
        const searching = GLib.get_monotonic_time() - this._openedAt < 12e6;
        this._indicator.sync(this._view, searching);
    }

    _syncDialog() {
        const prompt = this._view.prompt;
        if (this._dialog && this._dialogIp !== prompt?.ip) {
            this._dialog.close();
            this._dialog = null;
        }
        if (!prompt || this._dialog)
            return;
        this._dialogIp = prompt.ip;
        this._dialog = new CodeDialog(
            prompt,
            code => this._command({cmd: 'connect', target: prompt.ip, pin: code}),
            () => this.disconnect(prompt.ip));
        this._dialog.connect('destroy', () => (this._dialog = null));
        this._dialog.open();
    }

    _reportError(message) {
        // The daemon repeats its last error in every status reply.
        if (!message || message === this._lastError)
            return;
        this._lastError = message;
        Main.notify('ApfelTV', message);
    }
}
