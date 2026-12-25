//! Decides who may open the map: this computer only, or also others on the home network.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::process::Command;

/// Endings that home routers give local names. None can be registered on the internet.
const LOCAL_ENDINGS: [&str; 7] = ["", "local", "lan", "home", "home.arpa", "internal", "localdomain"];

#[derive(Clone)]
pub enum Access {
    ThisComputer,
    /// Holds this computer's name, in lower case.
    Network(String),
}

impl Access {
    pub fn network() -> Self {
        Self::Network(computer_name().unwrap_or_default())
    }

    pub fn listen_on(&self) -> Ipv4Addr {
        match self {
            Self::ThisComputer => Ipv4Addr::LOCALHOST,
            Self::Network(_) => Ipv4Addr::UNSPECIFIED,
        }
    }

    /// `host` is what the browser was asked to open. Checking it stops other websites reading
    /// the data (including your location) via DNS rebinding.
    pub fn allows(&self, host: &str, from: Option<IpAddr>) -> bool {
        let name = host.rsplit_once(':').map_or(host, |(name, _)| name).to_ascii_lowercase();
        if matches!(name.as_str(), "localhost" | "127.0.0.1") && from.is_none_or(|ip| ip.is_loopback()) {
            return true;
        }
        let Self::Network(own_name) = self else { return false };
        let named = match name.split_once('.').unwrap_or((&name, "")) {
            _ if name.parse::<Ipv4Addr>().is_ok() => true,
            (first, ending) => !own_name.is_empty() && first == own_name && LOCAL_ENDINGS.contains(&ending),
        };
        named && from.is_some_and(is_nearby)
    }
}

/// Whether the address is on a private network, so not the internet even if a router forwards it.
pub fn is_nearby(ip: IpAddr) -> bool {
    let IpAddr::V4(ip) = ip else { return false };
    let [a, b, ..] = ip.octets();
    let vpn = a == 100 && (64..128).contains(&b); // Shared range, used by Tailscale.
    ip.is_loopback() || ip.is_private() || ip.is_link_local() || vpn
}

fn computer_name() -> Option<String> {
    let run = |program: &str, args: &[&str]| {
        Command::new(program).args(args).output().ok().filter(|o| o.status.success()).map(|o| o.stdout)
    };
    // A Mac's name on the network can differ from its host name.
    let on_mac = if cfg!(target_os = "macos") { run("/usr/sbin/scutil", &["--get", "LocalHostName"]) } else { None };
    let name = on_mac.or_else(|| run("hostname", &[])).or_else(|| std::fs::read("/proc/sys/kernel/hostname").ok())?;
    let name = String::from_utf8(name).ok()?.trim().to_ascii_lowercase();
    name.split('.').next().filter(|n| !n.is_empty()).map(str::to_string)
}

/// Addresses to type on another device.
pub fn addresses(access: &Access, port: u16) -> Vec<String> {
    let mut list = Vec::new();
    if let Access::Network(name) = access
        && !name.is_empty()
    {
        list.push(format!("http://{name}.local:{port}"));
    }
    // Finds which of our addresses faces the network. Sends nothing.
    let facing = UdpSocket::bind("0.0.0.0:0").and_then(|s| s.connect("192.0.2.1:9").and_then(|_| s.local_addr()));
    if let Ok(SocketAddr::V4(a)) = facing {
        list.push(format!("http://{}:{port}", a.ip()));
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> Option<IpAddr> {
        Some(s.parse().unwrap())
    }

    #[test]
    fn this_computer_only_by_default() {
        let a = Access::ThisComputer;
        assert!(a.allows("localhost:8080", ip("127.0.0.1")) && a.allows("127.0.0.1:8080", ip("127.0.0.1")));
        assert!(!a.allows("evil.example:8080", ip("127.0.0.1")));
        assert!(!a.allows("localhost.evil.example", ip("127.0.0.1")));
        assert!(!a.allows("192.168.1.20:8080", ip("192.168.1.5")));
        assert!(!a.allows("localhost:8080", ip("192.168.1.5")));
        assert!(a.listen_on().is_loopback());
    }

    #[test]
    fn network_access_is_limited_to_nearby_devices_and_our_own_name() {
        let a = Access::Network("raspberrypi".into());
        let phone = ip("192.168.1.5");
        for host in ["192.168.1.20:8080", "raspberrypi:8080", "RaspberryPi.local:8080", "raspberrypi.home.arpa"] {
            assert!(a.allows(host, phone), "{host}");
        }
        for host in ["", "evil.example:8080", "raspberrypi.evil.example:8080", "otherpi.local:8080", "localhost:8080"] {
            assert!(!a.allows(host, phone), "{host}");
        }
        for from in [ip("8.8.8.8"), ip("100.128.0.1"), ip("2001:db8::1"), None] {
            assert!(!a.allows("192.168.1.20:8080", from), "{from:?}");
        }
        assert!(a.allows("100.70.0.2:8080", ip("100.70.0.3")));
        assert!(a.allows("localhost:8080", ip("127.0.0.1")));
        assert!(!Access::Network(String::new()).allows(".local:8080", phone));
    }
}
