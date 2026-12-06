//! LAN address discovery and QR code rendering.

use std::net::{IpAddr, Ipv4Addr};

fn is_private(ip: &Ipv4Addr) -> bool {
    ip.is_private()
}

fn rank(ip: &Ipv4Addr) -> u8 {
    let o = ip.octets();
    match o {
        [192, 168, ..] => 0,
        [10, ..] => 1,
        _ => 2,
    }
}

fn looks_virtual(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [
        "vethernet",
        "virtualbox",
        "vmware",
        "docker",
        "vbox",
        "wsl",
        "hyper-v",
        "loopback",
        "veth",
        "br-",
    ]
    .iter()
    .any(|k| n.contains(k))
}

/// Pick the addresses a phone on the same Wi-Fi could reach, best first.
pub fn pick_lan_ips(ifaces: &[(String, IpAddr)]) -> Vec<Ipv4Addr> {
    let mut all: Vec<(bool, Ipv4Addr)> = ifaces
        .iter()
        .filter_map(|(name, ip)| match ip {
            IpAddr::V4(v4) if !v4.is_loopback() && !v4.is_link_local() && is_private(v4) => {
                Some((looks_virtual(name), *v4))
            }
            _ => None,
        })
        .collect();
    let real: Vec<Ipv4Addr> = all.iter().filter(|(v, _)| !*v).map(|(_, ip)| *ip).collect();
    let mut out = if real.is_empty() {
        all.drain(..).map(|(_, ip)| ip).collect()
    } else {
        real
    };
    out.sort_by_key(rank);
    out.dedup();
    out
}

pub fn lan_ips() -> Vec<Ipv4Addr> {
    let ifaces = local_ip_address::list_afinet_netifas().unwrap_or_default();
    pick_lan_ips(&ifaces)
}

pub fn qr_svg(text: &str) -> Result<String, String> {
    use qrcode::render::svg;
    use qrcode::QrCode;
    let code = QrCode::new(text.as_bytes()).map_err(|e| e.to_string())?;
    Ok(code
        .render::<svg::Color>()
        .min_dimensions(220, 220)
        .dark_color(svg::Color("#0b1220"))
        .light_color(svg::Color("#ffffff"))
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v4(n: &str, a: [u8; 4]) -> (String, IpAddr) {
        (n.to_string(), IpAddr::V4(Ipv4Addr::from(a)))
    }

    #[test]
    fn prefers_real_wifi_over_virtual_adapters() {
        let list = vec![
            v4("Loopback", [127, 0, 0, 1]),
            v4("vEthernet (WSL)", [172, 20, 0, 1]),
            v4("Wi-Fi", [192, 168, 1, 23]),
            v4("Ethernet", [10, 0, 0, 5]),
            v4("Bluetooth", [169, 254, 3, 3]),
            v4("VPN", [100, 64, 0, 2]),
        ];
        assert_eq!(
            pick_lan_ips(&list),
            vec![Ipv4Addr::new(192, 168, 1, 23), Ipv4Addr::new(10, 0, 0, 5)]
        );
    }

    #[test]
    fn falls_back_to_virtual_when_nothing_else() {
        let list = vec![v4("vEthernet (Default Switch)", [172, 28, 0, 1])];
        assert_eq!(pick_lan_ips(&list), vec![Ipv4Addr::new(172, 28, 0, 1)]);
        assert!(pick_lan_ips(&[]).is_empty());
    }

    #[test]
    fn qr_svg_renders() {
        let s = qr_svg("http://192.168.1.23:8765/?t=abcdef").unwrap();
        assert!(s.starts_with("<?xml") || s.contains("<svg"));
        assert!(s.contains("</svg>"));
    }
}
