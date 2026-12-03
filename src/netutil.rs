//! Endereços locais (usados pelo modo local do Piik).

use std::net::{IpAddr, UdpSocket};

/// Endereços IPv4 locais úteis para convite: LAN, Tailscale (100.x),
/// ZeroTier, Radmin VPN (26.x), Hamachi (25.x)...
pub fn local_addrs() -> Vec<(String, IpAddr)> {
    let mut out = Vec::new();
    if let Ok(list) = if_addrs::get_if_addrs() {
        for iface in list {
            let ip = iface.ip();
            if iface.is_loopback() || !ip.is_ipv4() {
                continue;
            }
            if let IpAddr::V4(v4) = ip {
                if v4.is_link_local() {
                    continue;
                }
            }
            out.push((describe(&iface.name, ip), ip));
        }
    }
    if out.is_empty() {
        if let Some(ip) = primary_ip() {
            out.push(("Rede local".into(), ip));
        }
    }
    out.sort_by_key(|(_, ip)| *ip);
    out.dedup_by_key(|(_, ip)| *ip);
    out
}

fn describe(name: &str, ip: IpAddr) -> String {
    let lower = name.to_lowercase();
    if let IpAddr::V4(v4) = ip {
        let o = v4.octets();
        if lower.contains("tailscale") || (o[0] == 100 && (64..128).contains(&o[1])) {
            return format!("Tailscale ({name})");
        }
        if lower.contains("zerotier") || lower.starts_with("zt") {
            return format!("ZeroTier ({name})");
        }
        if lower.contains("radmin") || o[0] == 26 {
            return format!("Radmin VPN ({name})");
        }
        if lower.contains("hamachi") || o[0] == 25 {
            return format!("Hamachi ({name})");
        }
        if v4.is_private() {
            return format!("Rede local ({name})");
        }
    }
    name.to_string()
}

/// IP da interface que sai para a internet (não envia nenhum pacote).
pub fn primary_ip() -> Option<IpAddr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("1.1.1.1:80").ok()?;
    Some(s.local_addr().ok()?.ip())
}
