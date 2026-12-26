//! End-to-end test against pyatv's fake Companion device, an independent implementation of the
//! receiver side. Skipped unless APFELTV_FAKE_ATV=host:port is set; see tests/run.sh.

use apfeltv::discovery::Endpoint;
use apfeltv::remote::Remote;
use apfeltv::store::Store;
use serde_json::json;
use std::net::SocketAddr;

#[test]
fn pairs_and_presses_keys() {
    let Ok(addr) = std::env::var("APFELTV_FAKE_ATV") else {
        eprintln!("skipped: APFELTV_FAKE_ATV not set");
        return;
    };
    let addr: SocketAddr = addr.parse().unwrap();
    let dir = std::env::temp_dir().join(format!("apfeltv-fake-{}", std::process::id()));
    let open = || {
        Remote::with_finder(
            Store::new(dir.join("remote.json")),
            Box::new(move |_| {
                Ok(Endpoint {
                    id: "fake".into(),
                    addr,
                })
            }),
        )
    };
    let target = "127.0.0.1";
    let mut remote = open();

    let reply = remote.handle(&json!({"cmd": "remote_key", "target": target, "key": "up"}));
    assert_eq!(reply["needs_pairing"], true, "{reply}");

    let ok = json!({"ok": true});
    assert_eq!(
        remote.handle(&json!({"cmd": "remote_pair", "target": target})),
        ok
    );
    let reply = remote.handle(&json!({"cmd": "remote_pair", "target": target, "pin": "9999"}));
    assert_eq!(reply["ok"], false, "a wrong code must fail: {reply}");

    assert_eq!(
        remote.handle(&json!({"cmd": "remote_pair", "target": target})),
        ok
    );
    assert_eq!(
        remote.handle(&json!({"cmd": "remote_pair", "target": target, "pin": "1111"})),
        ok
    );

    // A new process with only the saved pairing.
    let mut remote = open();
    for key in [
        "up",
        "down",
        "left",
        "right",
        "select",
        "menu",
        "home",
        "play_pause",
        "volume_up",
    ] {
        let reply = remote.handle(&json!({"cmd": "remote_key", "target": target, "key": key}));
        assert_eq!(reply, ok, "{key}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}
