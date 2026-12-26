// Run with: gjs -m tests/model.test.js
import {remoteKey, viewModel} from '../gnome-extension/apfeltv@perkelelabs.com/model.js';

let failed = 0;
function eq(actual, expected, what) {
    const [a, e] = [JSON.stringify(actual), JSON.stringify(expected)];
    if (a !== e) {
        failed++;
        printerr(`FAIL ${what}: got ${a}, want ${e}`);
    }
}

const devices = [
    {name: 'Office', ip: '10.0.0.3', device_id: 'B'},
    {name: 'Den', ip: '10.0.0.2', device_id: 'A', model: 'AppleTV14,1'},
    {name: 'Speaker', ip: '10.0.0.4', device_id: 'C', audio_only: true},
];

let v = viewModel(null, []);
eq([v.active, v.subtitle, v.rows, v.prompt], [false, null, [], null], 'daemon down');

v = viewModel({ok: true, streams: []}, devices);
eq(v.rows.map(r => r.name), ['Den', 'Office'], 'sorted, speakers hidden');

v = viewModel({streams: [{device: 'Den', device_ip: '10.0.0.2', state: 'streaming'}]}, devices);
eq([v.active, v.streaming, v.subtitle], [true, true, 'Den'], 'streaming');
eq(v.rows[0].label, 'Den  (Mirroring)', 'row label');

v = viewModel({streams: [{device: '', device_ip: '10.0.0.2', state: 'pin_required', credential_kind: 'pin'}]}, devices);
eq(v.prompt, {ip: '10.0.0.2', name: 'Den', kind: 'pin'}, 'pin prompt uses discovered name');
eq([v.active, v.streaming, v.subtitle], [true, false, 'Waiting for code'], 'waiting');

v = viewModel({streams: [{device: 'Gone', device_ip: '10.0.0.9', state: 'streaming'}]}, []);
eq(v.rows.map(r => [r.name, r.state]), [['Gone', 'streaming']], 'stream without discovery');

v = viewModel({streams: [
    {device: 'Den', device_ip: '10.0.0.2', state: 'streaming'},
    {device: 'Office', device_ip: '10.0.0.3', state: 'connecting'},
]}, devices);
eq(v.subtitle, '2 receivers', 'several receivers');

eq(viewModel(null, devices).rows.map(r => r.remote), [true, false], 'remote only for Apple TV');
eq([remoteKey('Up'), remoteKey('q'), remoteKey('toString')], ['up', null, null], 'remote keys');

if (failed)
    throw new Error(`${failed} failed`);
print('model tests ok');
