#!/usr/bin/env python3
"""Fake ApfelTV daemon for UI tests: no network, no capture. Usage: mock_daemon.py SOCKET"""
import json, os, socket, sys

path = sys.argv[1]
if os.path.exists(path):
    os.unlink(path)
server = socket.socket(socket.AF_UNIX)
server.bind(path)
server.listen()
devices = [
    {"name": "Living Room", "ip": "10.0.0.2", "port": 7000, "device_id": "A", "model": "AppleTV14,1"},
    {"name": "Office", "ip": "10.0.0.3", "port": 7000, "device_id": "B", "model": "AppleTV14,1"},
]
names = {d["ip"]: d["name"] for d in devices}
streams = {}
paired = False
while True:
    conn, _ = server.accept()
    with conn:
        line = conn.makefile().readline()
        if not line:
            continue
        req = json.loads(line)
        cmd, ip = req["cmd"], req.get("target")
        print(json.dumps(req), flush=True) if cmd not in ("status", "devices") else None
        reply = {"ok": True}
        if cmd == "connect" and req.get("pin"):
            streams[ip] = "streaming"
        elif cmd == "connect":
            streams[ip] = "pin_required"
        elif cmd == "disconnect":
            streams.pop(ip, None) if ip else streams.clear()
        elif cmd == "remote_pair" and req.get("pin"):
            paired = True
        elif cmd in ("remote_open", "remote_key") and not paired:
            reply = {"ok": False, "needs_pairing": True, "error": "not paired"}
        elif cmd == "devices":
            reply["devices"] = devices
        reply["streams"] = [
            {"device": names[i], "device_ip": i, "state": s,
             **({"credential_kind": "pin"} if s == "pin_required" else {})}
            for i, s in streams.items()
        ]
        conn.sendall(json.dumps(reply).encode() + b"\n")
