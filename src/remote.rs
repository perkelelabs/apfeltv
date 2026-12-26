//! Remote control requests of the daemon, one session or pending pairing per receiver.

use crate::companion::{Key, PendingPairing, Session};
use crate::discovery::{self, Endpoint};
use crate::store::Store;
use crate::{Error, Result};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::net::Ipv4Addr;

type Finder = Box<dyn Fn(Ipv4Addr) -> Result<Endpoint> + Send>;

pub struct Remote {
    store: Store,
    find: Finder,
    endpoints: HashMap<Ipv4Addr, Endpoint>,
    sessions: HashMap<Ipv4Addr, Session>,
    pairings: HashMap<Ipv4Addr, PendingPairing>,
}

impl Remote {
    pub fn new(store: Store) -> Self {
        Self::with_finder(store, Box::new(discovery::find))
    }

    pub fn with_finder(store: Store, find: Finder) -> Self {
        Self {
            store,
            find,
            endpoints: HashMap::new(),
            sessions: HashMap::new(),
            pairings: HashMap::new(),
        }
    }

    /// Handle a `remote_*` request.
    pub fn handle(&mut self, request: &Value) -> Value {
        match self.dispatch(request) {
            Ok(()) => json!({"ok": true}),
            Err(err) => json!({
                "ok": false,
                "error": err.to_string(),
                "needs_pairing": err == Error::NeedsPairing,
            }),
        }
    }

    fn dispatch(&mut self, request: &Value) -> Result<()> {
        let target: Ipv4Addr = request["target"]
            .as_str()
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| Error::new("target must be an IPv4 address"))?;
        match request["cmd"].as_str() {
            Some("remote_open") => self.session(target).map(drop),
            Some("remote_key") => {
                let key = request["key"]
                    .as_str()
                    .and_then(Key::parse)
                    .ok_or_else(|| Error::new("unknown key"))?;
                self.press(target, key, request["hold"].as_bool().unwrap_or(false))
            }
            Some("remote_pair") => match request["pin"].as_str() {
                None => self.start_pairing(target),
                Some(pin) => self.finish_pairing(target, pin),
            },
            Some("remote_cancel") => {
                self.pairings.remove(&target);
                Ok(())
            }
            _ => Err(Error::new("unknown command")),
        }
    }

    fn endpoint(&mut self, target: Ipv4Addr) -> Result<Endpoint> {
        if let Some(endpoint) = self.endpoints.get(&target) {
            return Ok(endpoint.clone());
        }
        let endpoint = (self.find)(target)?;
        self.endpoints.insert(target, endpoint.clone());
        Ok(endpoint)
    }

    fn session(&mut self, target: Ipv4Addr) -> Result<&mut Session> {
        if !self.sessions.contains_key(&target) {
            let endpoint = self.endpoint(target)?;
            let credentials = self.store.get(&endpoint.id)?.ok_or(Error::NeedsPairing)?;
            let session = Session::open(endpoint.addr, &credentials).inspect_err(|_| {
                // The port changes when the receiver restarts.
                self.endpoints.remove(&target);
            })?;
            self.sessions.insert(target, session);
        }
        Ok(self.sessions.get_mut(&target).expect("just inserted"))
    }

    fn press(&mut self, target: Ipv4Addr, key: Key, hold: bool) -> Result<()> {
        let reused = self.sessions.contains_key(&target);
        let result = self.session(target)?.press(key, hold);
        if result.is_err() {
            self.sessions.remove(&target);
            // An idle session may have been closed by the receiver; a fresh one was not.
            if reused {
                return self.session(target)?.press(key, hold);
            }
        }
        result
    }

    fn start_pairing(&mut self, target: Ipv4Addr) -> Result<()> {
        self.pairings.remove(&target);
        self.sessions.remove(&target);
        let endpoint = self.endpoint(target)?;
        let pending = PendingPairing::start(endpoint.addr).inspect_err(|_| {
            self.endpoints.remove(&target);
        })?;
        self.pairings.insert(target, pending);
        Ok(())
    }

    fn finish_pairing(&mut self, target: Ipv4Addr, pin: &str) -> Result<()> {
        let pending = self
            .pairings
            .remove(&target)
            .ok_or_else(|| Error::new("no pairing in progress"))?;
        let credentials = pending.finish(pin)?;
        let endpoint = self.endpoint(target)?;
        self.store.put(&endpoint.id, &credentials)
    }
}
