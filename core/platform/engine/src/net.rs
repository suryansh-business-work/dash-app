//! Which addresses are on the open internet. A portal that opens an address a person typed asks this first, so nobody
//! can make a server read another machine of the platform.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_documentation()
        || a == 0
        // Carrier networks, protocol assignments, benchmarks, multicast and reserved ranges.
        || (a == 100 && (64..128).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (b == 18 || b == 19))
        || a >= 224)
}

/// Is this an address on the open internet?
#[must_use]
pub fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => public_v4(v),
        IpAddr::V6(v) => {
            if let Some(v4) = v.to_ipv4_mapped() {
                return public_v4(v4);
            }
            let s = v.segments();
            // Only global unicast, without the ranges that carry an IPv4 address inside, that are for protocols
            // (2001::/23) or for examples.
            (s[0] & 0xE000) == 0x2000
                && s[0] != 0x2002
                && !(s[0] == 0x2001 && (s[1] < 0x0200 || s[1] == 0x0DB8))
        }
    }
}

/// The addresses of a name, for a call over https; an error in words when it has none or one of them is inside. Connect
/// to exactly these (`resolve_to_addrs`), so that a name which changes its mind cannot lead inside.
pub async fn public_addresses(host: &str) -> Result<Vec<SocketAddr>, String> {
    let missing = || format!("{host} was not found.");
    let found = tokio::net::lookup_host((host, 443)).await;
    let found: Vec<SocketAddr> = found.map_err(|_| missing())?.collect();
    if found.is_empty() {
        return Err(missing());
    }
    if !found.iter().all(|a| public_ip(a.ip())) {
        return Err(format!("{host} is not a public address."));
    }
    Ok(found)
}

/// A name of a domain as people write it: lower case, labels of letters, digits and hyphens.
pub fn domain_ok(d: &str) -> bool {
    d.len() <= 253
        && d.contains('.')
        && d.split('.').all(|l| {
            (1..=63).contains(&l.len())
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        })
}

#[cfg(test)]
mod tests {
    use super::{public_addresses, public_ip};

    #[tokio::test]
    async fn a_name_must_lead_outside() {
        let no = public_addresses("localhost").await.unwrap_err();
        assert_eq!(no, "localhost is not a public address.");
        let no = public_addresses("nothing-here.invalid").await.unwrap_err();
        assert_eq!(no, "nothing-here.invalid was not found.");
    }

    #[test]
    fn only_the_open_internet_is_public() {
        let open = |ip: &str| public_ip(ip.parse().unwrap());
        for ip in [
            "8.8.8.8",
            "148.135.136.107",
            "2606:4700::1111",
            "2001:4860:4860::8888",
            "::ffff:8.8.8.8",
        ] {
            assert!(open(ip), "{ip}");
        }
        for ip in [
            "0.0.0.0",
            "10.0.0.1",
            "100.64.0.1",
            "127.0.0.1",
            "169.254.169.254",
            "172.17.0.2",
            "192.0.0.8",
            "192.0.2.1",
            "192.168.1.1",
            "198.18.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::127.0.0.1",
            "::ffff:10.0.0.1",
            "100::1",
            "2001::1",
            "2001:2::1",
            "2001:1ff::1",
            "2001:db8::1",
            "2002:7f00:1::",
            "64:ff9b::7f00:1",
            "64:ff9b:1::1",
            "fc00::1",
            "fe80::1",
            "fec0::1",
            "ff02::1",
        ] {
            assert!(!open(ip), "{ip}");
        }
    }
}
