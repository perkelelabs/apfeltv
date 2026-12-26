//! Finds the Companion service of a receiver through Avahi.

use crate::{Error, Result};
use std::net::{Ipv4Addr, SocketAddr};
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    /// Survives address changes, so pairings are stored under it.
    pub id: String,
    pub addr: SocketAddr,
}

pub fn find(target: Ipv4Addr) -> Result<Endpoint> {
    let output = Command::new("avahi-browse")
        .args([
            "--resolve",
            "--parsable",
            "--no-db-lookup",
            "--terminate",
            "_companion-link._tcp",
        ])
        .output()
        .map_err(|err| Error::new(format!("cannot run avahi-browse: {err}")))?;
    parse(&String::from_utf8_lossy(&output.stdout), target)
        .ok_or_else(|| Error::new("the receiver does not offer remote control on this network"))
}

/// `=;iface;proto;name;type;domain;host;address;port;"key=value" ...`
fn parse(output: &str, target: Ipv4Addr) -> Option<Endpoint> {
    output.lines().find_map(|line| {
        let mut fields = line.splitn(10, ';');
        if fields.next()? != "=" {
            return None;
        }
        let name = fields.nth(2)?;
        let address: Ipv4Addr = fields.nth(3)?.parse().ok()?;
        let port: u16 = fields.next()?.parse().ok()?;
        let txt = fields.next().unwrap_or("");
        let id = txt
            .split('"')
            .find_map(|item| item.strip_prefix("rpMRtID="))
            .unwrap_or(name);
        (address == target).then(|| Endpoint {
            id: id.to_owned(),
            addr: (address, port).into(),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUTPUT: &str = "+;wlan0;IPv4;Den;_companion-link._tcp;local\n\
        =;wlan0;IPv6;Mac;_companion-link._tcp;local;mac.local;10.0.0.9;49153;\"rpMac=0\"\n\
        =;wlan0;IPv6;Den;_companion-link._tcp;local;den.local;10.0.0.2;57081;\"rpMRtID=AB-12\" \"rpMd=AppleTV14,1\"\n\
        =;wlan0;IPv6;Six;_companion-link._tcp;local;six.local;fe80::1;1;\n";

    #[test]
    fn picks_the_target_and_its_stable_id() {
        let den = parse(OUTPUT, Ipv4Addr::new(10, 0, 0, 2)).unwrap();
        assert_eq!(den.id, "AB-12");
        assert_eq!(den.addr, "10.0.0.2:57081".parse().unwrap());
        let mac = parse(OUTPUT, Ipv4Addr::new(10, 0, 0, 9)).unwrap();
        assert_eq!(mac.id, "Mac");
        assert_eq!(parse(OUTPUT, Ipv4Addr::new(10, 0, 0, 3)), None);
    }
}
