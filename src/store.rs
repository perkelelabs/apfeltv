//! Saved remote pairings, readable only by the user.

use crate::pairing::Credentials;
use crate::{Error, Result};
use serde_json::{Map, Value, json};
use std::fs;
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;

pub struct Store {
    path: PathBuf,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(value: &Value) -> Option<Vec<u8>> {
    let s = value
        .as_str()
        .filter(|s| s.is_ascii() && s.len() % 2 == 0)?;
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

impl Store {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    fn load(&self) -> Result<Map<String, Value>> {
        match fs::read(&self.path) {
            Ok(data) => serde_json::from_slice(&data)
                .map_err(|err| Error::new(format!("{}: {err}", self.path.display()))),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(Map::new()),
            Err(err) => Err(err.into()),
        }
    }

    pub fn get(&self, id: &str) -> Result<Option<Credentials>> {
        let all = self.load()?;
        Ok(all.get(id).and_then(|entry| {
            Some(Credentials {
                client_id: entry["client_id"].as_str()?.to_owned(),
                client_secret: unhex(&entry["client_secret"])?.try_into().ok()?,
                device_id: unhex(&entry["device_id"])?,
                device_public: unhex(&entry["device_public"])?.try_into().ok()?,
            })
        }))
    }

    pub fn put(&self, id: &str, c: &Credentials) -> Result<()> {
        let mut all = self.load()?;
        all.insert(
            id.to_owned(),
            json!({
                "client_id": c.client_id,
                "client_secret": hex(&c.client_secret),
                "device_id": hex(&c.device_id),
                "device_public": hex(&c.device_public),
            }),
        );
        if let Some(dir) = self.path.parent() {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)?;
        }
        let temp = self.path.with_extension("tmp");
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&temp)?;
        file.write_all(format!("{:#}\n", Value::Object(all)).as_bytes())?;
        file.sync_all()?;
        fs::rename(&temp, &self.path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn saves_privately_and_loads_back() {
        let dir = std::env::temp_dir().join(format!("apfeltv-store-{}", std::process::id()));
        let store = Store::new(dir.join("remote.json"));
        assert!(store.get("a").unwrap().is_none());
        let creds = |n: u8| Credentials {
            client_id: format!("id-{n}"),
            client_secret: [n; 32],
            device_id: vec![n, 0xff],
            device_public: [n + 1; 32],
        };
        store.put("a", &creds(1)).unwrap();
        store.put("b", &creds(5)).unwrap();
        assert!(store.get("a").unwrap() == Some(creds(1)));
        assert!(store.get("b").unwrap() == Some(creds(5)));
        let mode = fs::metadata(dir.join("remote.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        fs::remove_dir_all(dir).unwrap();
    }
}
