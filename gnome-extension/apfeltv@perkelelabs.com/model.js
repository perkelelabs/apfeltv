// Pure translation from daemon replies to what the menu shows. No GNOME imports, so it can be
// unit tested with plain gjs.

const STATE_LABELS = {
    connecting: 'Connecting...',
    pin_required: 'Waiting for code',
    streaming: 'Mirroring',
};

/**
 * @param {object|null} status reply to {"cmd":"status"}, or null when the daemon is not running
 * @param {object[]} devices `devices` from the reply to {"cmd":"devices"}
 */
export function viewModel(status, devices) {
    const streams = status?.streams ?? [];
    const rows = new Map();

    for (const d of devices ?? []) {
        if (!d.audio_only)
            rows.set(d.ip, {
                ip: d.ip,
                deviceId: d.device_id ?? '',
                name: d.name || d.ip,
                state: 'idle',
                // Macs also receive AirPlay, but only an Apple TV takes remote commands.
                remote: (d.model ?? '').startsWith('AppleTV'),
            });
    }
    // A stream stays listed even if its receiver drops out of discovery.
    for (const s of streams) {
        const row = rows.get(s.device_ip) ??
            {ip: s.device_ip, deviceId: '', name: s.device || s.device_ip, remote: false};
        rows.set(s.device_ip, {...row, state: s.state});
    }

    const sorted = [...rows.values()]
        .map(r => ({...r, label: STATE_LABELS[r.state] ? `${r.name}  (${STATE_LABELS[r.state]})` : r.name}))
        .sort((a, b) => a.name.localeCompare(b.name) || a.ip.localeCompare(b.ip));
    const active = sorted.filter(r => r.state !== 'idle');
    const waiting = streams.find(s => s.state === 'pin_required');

    let subtitle = null;
    if (active.length === 1)
        subtitle = active[0].state === 'streaming' ? active[0].name : STATE_LABELS[active[0].state] ?? active[0].name;
    else if (active.length > 1)
        subtitle = `${active.length} receivers`;

    return {
        active: active.length > 0,
        streaming: active.some(r => r.state === 'streaming'),
        subtitle,
        rows: sorted,
        prompt: waiting
            ? {
                ip: waiting.device_ip,
                name: rows.get(waiting.device_ip).name,
                kind: waiting.credential_kind === 'password' ? 'password' : 'pin',
            }
            : null,
        error: status?.error ?? '',
    };
}

const REMOTE_KEYS = {
    Up: 'up',
    Down: 'down',
    Left: 'left',
    Right: 'right',
    Return: 'select',
    KP_Enter: 'select',
    BackSpace: 'menu',
    space: 'play_pause',
    h: 'home',
    plus: 'volume_up',
    KP_Add: 'volume_up',
    minus: 'volume_down',
    KP_Subtract: 'volume_down',
};

/** Remote button for an X keysym name, or null. */
export function remoteKey(keysymName) {
    return Object.hasOwn(REMOTE_KEYS, keysymName) ? REMOTE_KEYS[keysymName] : null;
}
