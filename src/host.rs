//! Which hosts a download link may point at. Links to this machine and to
//! private networks are refused, so an agent cannot use PDM to reach services
//! that are not on the internet.
//!
//! The host is parsed strictly and the way a browser reads it: numbers in
//! decimal, octal or hexadecimal and short dotted forms all mean an IPv4
//! address. Anything that cannot be told apart from an internal address is
//! refused. A name that resolves to an internal address through DNS is not
//! caught here; only the daemon's own connection could see that.
//!
//! Only ASCII is accepted in a host. URL parsers map look-alike characters
//! (circled and full-width digits, soft hyphens, ideographic full stops) onto
//! ASCII before they read an address, so any rule written for the characters
//! as sent could be bypassed. International names are given in their `xn--`
//! form instead.

use std::net::{Ipv4Addr, Ipv6Addr};
use std::str::FromStr;

use crate::error::{Error, Result};

/// With the `local-test-hosts` feature, loopback links are allowed so that the
/// program can be tested against a server on the same machine. The feature is
/// not part of any release build.
const LOOPBACK_ALLOWED: bool = cfg!(feature = "local-test-hosts");

/// Checks the authority part of a link (`host`, `host:port`, `[v6]:port`).
pub fn check_authority(authority: &str) -> Result<()> {
    let host = host_of(authority)?;
    if let Some(inner) = host.strip_prefix('[') {
        let inner = inner
            .strip_suffix(']')
            .ok_or_else(|| Error::invalid("url has a malformed IPv6 address"))?;
        let addr = Ipv6Addr::from_str(inner)
            .map_err(|_| Error::invalid("url has an IPv6 address that cannot be read"))?;
        return refuse_if_internal(is_internal_v6(&addr));
    }
    check_name_or_v4(host)
}

/// The host part of an authority, with brackets kept for IPv6. The port is
/// validated and dropped.
fn host_of(authority: &str) -> Result<&str> {
    if !authority.is_ascii() {
        return Err(Error::invalid(
            "url host must be plain ASCII; write international names in their xn-- form",
        ));
    }
    if authority.contains(['\\', '%']) {
        return Err(Error::invalid(
            "url host has an escape this program refuses",
        ));
    }
    let (host, port) = if authority.starts_with('[') {
        let close = authority
            .find(']')
            .ok_or_else(|| Error::invalid("url has a malformed IPv6 address"))?;
        let (host, rest) = authority.split_at(close + 1);
        (host, rest.strip_prefix(':'))
    } else {
        match authority.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    if let Some(port) = port {
        if port.is_empty() || port.len() > 5 || !port.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Error::invalid("url has a bad port"));
        }
    } else if authority.starts_with('[') && !authority.ends_with(']') {
        return Err(Error::invalid("url has a malformed IPv6 address"));
    }
    if host.is_empty() {
        return Err(Error::invalid("url has no host"));
    }
    Ok(host)
}

fn check_name_or_v4(host: &str) -> Result<()> {
    let host = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
    if host.is_empty() {
        return Err(Error::invalid("url has no host"));
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.iter().any(|l| l.is_empty()) {
        return Err(Error::invalid("url host has an empty part"));
    }
    if labels.iter().any(|l| {
        !l.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    }) {
        return Err(Error::invalid(
            "url host has characters a host name cannot have",
        ));
    }

    // An `xn--` label is otherwise accepted as an ordinary ASCII name. Its
    // decoded form is only a name that differs from what we checked when the
    // encoded part is empty or ends in a hyphen, because then the hyphen is
    // dropped and the label decodes to its own ASCII prefix (`xn--127-` is
    // `127`, `xn--localhost-` is `localhost`). A real international label
    // always has encoded characters after its last hyphen, so refuse these.
    if labels.iter().any(|l| is_malformed_punycode(l)) {
        return Err(Error::invalid("url host has a malformed xn-- label"));
    }
    if looks_numeric(labels[labels.len() - 1]) {
        let addr = parse_ipv4(&labels)
            .ok_or_else(|| Error::invalid("url host looks like an IPv4 address but is not one"))?;
        return refuse_if_internal(is_internal_v4(addr));
    }

    let internal_name = host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal");
    if internal_name {
        return refuse_if_internal(!(LOOPBACK_ALLOWED && is_localhost(&host)));
    }
    if labels.len() == 1 {
        // A bare name such as `nas` or `router` is looked up through the
        // machine's own search domains and is nearly always local.
        return Err(Error::invalid(
            "url host is a single-label name; use the full address",
        ));
    }
    Ok(())
}

fn is_malformed_punycode(label: &str) -> bool {
    label
        .strip_prefix("xn--")
        .is_some_and(|rest| rest.is_empty() || rest.ends_with('-'))
}

fn is_localhost(host: &str) -> bool {
    host == "localhost" || host.ends_with(".localhost")
}

fn refuse_if_internal(internal: bool) -> Result<()> {
    if internal {
        Err(Error::invalid(
            "links to this computer or to a private network are not allowed",
        ))
    } else {
        Ok(())
    }
}

fn looks_numeric(label: &str) -> bool {
    if label.is_empty() {
        return false;
    }
    if let Some(hex) = label.strip_prefix("0x") {
        return hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    label.bytes().all(|b| b.is_ascii_digit())
}

/// The browser rules for a host whose last label is a number: one to four
/// numbers, each in decimal, octal (leading zero) or hexadecimal (`0x`), the
/// last one filling the remaining bytes. `None` for anything else.
fn parse_ipv4(labels: &[&str]) -> Option<Ipv4Addr> {
    if labels.len() > 4 {
        return None;
    }
    let mut numbers = Vec::with_capacity(labels.len());
    for label in labels {
        let (digits, radix) = if let Some(hex) = label.strip_prefix("0x") {
            (hex, 16)
        } else if label.len() > 1 && label.starts_with('0') {
            (&label[1..], 8)
        } else {
            (*label, 10)
        };
        let value = if digits.is_empty() {
            0
        } else {
            u64::from_str_radix(digits, radix).ok()?
        };
        numbers.push(value);
    }
    let (last, head) = numbers.split_last()?;
    if head.iter().any(|&n| n > 255) {
        return None;
    }
    if *last >= 256u64.pow(5 - labels.len() as u32) {
        return None;
    }
    let mut value = *last;
    for (i, n) in head.iter().enumerate() {
        value += n << (8 * (3 - i));
    }
    Some(Ipv4Addr::from(value as u32))
}

fn is_internal_v4(addr: Ipv4Addr) -> bool {
    if addr.is_loopback() && LOOPBACK_ALLOWED {
        return false;
    }
    let [a, b, ..] = addr.octets();
    a == 0
        || a == 10
        || a == 127
        || (a == 100 && (64..=127).contains(&b))
        || (a == 169 && b == 254)
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && b == 168)
        || (a == 198 && (b == 18 || b == 19))
        // Multicast, reserved and the broadcast address.
        || a >= 224
}

fn is_internal_v6(addr: &Ipv6Addr) -> bool {
    if *addr == Ipv6Addr::LOCALHOST {
        return !LOOPBACK_ALLOWED;
    }
    let s = addr.segments();
    if let Some(v4) = embedded_v4(&s) {
        return is_internal_v4(v4);
    }
    // 6to4 carries an IPv4 address that the gateway connects to.
    if s[0] == 0x2002 {
        return is_internal_v4(Ipv4Addr::new(
            (s[1] >> 8) as u8,
            s[1] as u8,
            (s[2] >> 8) as u8,
            s[2] as u8,
        ));
    }
    // Teredo and the local-use NAT64 prefix tunnel to addresses chosen by a
    // third party.
    let teredo = s[0] == 0x2001 && s[1] == 0;
    let local_nat64 = s[..3] == [0x64, 0xff9b, 1];
    // Link-local, site-local, unique-local and multicast.
    teredo
        || local_nat64
        || (s[0] & 0xffc0) == 0xfe80
        || (s[0] & 0xffc0) == 0xfec0
        || (s[0] & 0xfe00) == 0xfc00
        || (s[0] & 0xff00) == 0xff00
}

/// The IPv4 address inside an IPv4-compatible (`::a.b.c.d`, which includes
/// `::`), IPv4-mapped (`::ffff:a.b.c.d`) or NAT64 (`64:ff9b::a.b.c.d`) address.
fn embedded_v4(s: &[u16; 8]) -> Option<Ipv4Addr> {
    let compatible = s[..6] == [0; 6];
    let mapped = s[..5] == [0; 5] && s[5] == 0xffff;
    let nat64 = s[..6] == [0x64, 0xff9b, 0, 0, 0, 0];
    (compatible || mapped || nat64)
        .then(|| Ipv4Addr::new((s[6] >> 8) as u8, s[6] as u8, (s[7] >> 8) as u8, s[7] as u8))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(authority: &str) -> bool {
        check_authority(authority).is_err()
    }

    #[test]
    fn ordinary_public_hosts_pass() {
        for host in [
            "example.com",
            "Example.COM:8443",
            "cdn-1.example.co.uk",
            "xn--mgbaam7a8h.ir",
            "xn--80ak6aa92e.com",
            "198.17.255.255",
            "198.20.0.1",
            "[2002:808:808::1]",
            "[2001:db8::1]",
            "93.184.216.34",
            "8.8.8.8:80",
            "172.15.0.1",
            "172.32.0.1",
            "100.63.255.255",
            "100.128.0.1",
            "169.253.1.1",
            "192.169.0.1",
            "223.255.255.255",
            "[2606:4700::1111]",
            "[2606:4700::1111]:443",
            "[::ffff:8.8.8.8]",
            "1.2.3.4.example.com",
            "example.com.",
            "localhost.example.com",
            "notlocalhost.com",
        ] {
            assert!(check_authority(host).is_ok(), "{host}");
        }
    }

    #[test]
    fn internal_suffixes_are_refused() {
        for host in [
            "printer.local",
            "nas.LOCAL.",
            "db.internal",
            "a.b.internal:5432",
        ] {
            assert!(refused(host), "{host}");
        }
    }

    #[cfg(not(feature = "local-test-hosts"))]
    #[test]
    fn localhost_names_are_refused() {
        for host in [
            "localhost",
            "LOCALHOST",
            "localhost.",
            "localhost:8080",
            "app.localhost",
            "a.b.localhost",
        ] {
            assert!(refused(host), "{host}");
        }
    }

    #[test]
    fn bare_names_are_refused() {
        for host in ["nas", "router:8080", "intranet."] {
            assert!(refused(host), "{host}");
        }
    }

    #[test]
    fn private_and_special_ipv4_ranges_are_refused() {
        for host in [
            "0.0.0.0",
            "0.1.2.3",
            "10.0.0.1",
            "10.255.255.255",
            "100.64.0.1",
            "100.127.255.255",
            "169.254.169.254",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.0.1",
            "192.168.255.255",
            "224.0.0.1",
            "239.255.255.250",
            "240.0.0.1",
            "255.255.255.255",
            "10.0.0.1:8080",
            "198.18.0.1",
            "198.19.255.255",
        ] {
            assert!(refused(host), "{host}");
        }
    }

    #[cfg(not(feature = "local-test-hosts"))]
    #[test]
    fn loopback_is_refused_in_every_spelling() {
        for host in [
            "127.0.0.1",
            "127.255.255.254",
            "127.1",
            "127.0.1",
            "2130706433",
            "0x7f000001",
            "0x7f.1",
            "0x7f.0.0.1",
            "0177.0.0.1",
            "0177.1",
            "017700000001",
            "127.0.0.1.",
            "[::1]",
            "[0:0:0:0:0:0:0:1]",
            "[::ffff:127.0.0.1]",
            "[::ffff:7f00:1]",
            "[::127.0.0.1]",
            "[64:ff9b::7f00:1]",
            "[2002:7f00:1::1]",
            "１２７。０。０。１",
            "127.0.0.1:80",
            "[::1]:80",
        ] {
            assert!(refused(host), "{host}");
        }
    }

    #[cfg(feature = "local-test-hosts")]
    #[test]
    fn the_test_feature_allows_loopback_and_nothing_else() {
        for host in [
            "127.0.0.1",
            "127.0.0.1:8765",
            "localhost:8765",
            "[::1]:80",
            "[::ffff:127.0.0.1]",
        ] {
            assert!(!refused(host), "{host}");
        }
        for host in [
            "10.0.0.1",
            "192.168.1.1",
            "0.0.0.0",
            "169.254.169.254",
            "[fe80::1]",
            "printer.local",
        ] {
            assert!(refused(host), "{host}");
        }
    }

    #[test]
    fn ipv6_special_ranges_are_refused() {
        for host in [
            "[::]",
            "[fe80::1]",
            "[febf::1]",
            "[fc00::1]",
            "[fd12:3456::1]",
            "[ff02::1]",
            "[::ffff:10.0.0.1]",
            "[::ffff:192.168.1.1]",
            "[::ffff:a00:1]",
            "[::ffff:0.0.0.0]",
            "[::10.0.0.1]",
            "[64:ff9b::a00:1]",
            "[2002:c0a8:101::]",
            "[2002:a00:1:1::1]",
            "[2001::1]",
            "[2001:0:4136:e378:8000:63bf:3fff:fdd2]",
            "[64:ff9b:1::1]",
            "[64:ff9b:1:ffff::1]",
            "[fec0::1]",
            "[feff::1]",
            "[fe80::1%25eth0]",
            "[fe80::1%eth0]",
        ] {
            assert!(refused(host), "{host}");
        }
    }

    #[test]
    fn odd_numeric_hosts_are_refused_not_guessed() {
        for host in [
            "1.2.3.4.5",
            "256.1.1.1",
            "1.2.3.256",
            "4294967296",
            "0x100000000",
            "08.1.1.1",
            "09",
            "0xg",
            "999999999999999999999999",
        ] {
            assert!(refused(host), "{host}");
        }
    }

    #[test]
    fn malformed_authorities_are_refused() {
        for authority in [
            "",
            ":80",
            "example.com:",
            "example.com:80x",
            "example.com:123456",
            "[::1",
            "[::1]x",
            "[]",
            "[not-an-address]",
            "::1",
            "exa%6dple.com",
            "%31%32%37.0.0.1",
            "example.com\\@evil.test",
            "a..b",
            ".example.com",
            "ex ample.com",
            "ex!ample.com",
            "a$.com",
        ] {
            assert!(refused(authority), "{authority:?}");
        }
    }

    #[test]
    fn non_ascii_hosts_are_refused_in_every_form() {
        for host in [
            // Circled digits.
            "\u{2460}\u{2461}\u{2466}.\u{24ea}.\u{24ea}.\u{2460}",
            // Full-width digits and ideographic full stops.
            "\u{ff11}\u{ff12}\u{ff17}\u{3002}\u{ff10}\u{3002}\u{ff10}\u{3002}\u{ff11}",
            "\u{ff11}\u{ff12}\u{ff17}.0.0.1",
            // Mathematical bold, double-struck and monospace digits.
            "\u{1d7ce}.\u{1d7ce}.\u{1d7ce}.\u{1d7ce}",
            "\u{1d7d9}\u{1d7da}\u{1d7df}.0.0.1",
            "\u{1d7f7}\u{1d7f8}\u{1d7fd}.0.0.1",
            // Superscript and subscript digits.
            "\u{b9}\u{b2}\u{2077}.0.0.1",
            "\u{2081}\u{2082}\u{2087}.0.0.1",
            // Soft hyphen inside addresses and internal names.
            "192.168.1.1\u{ad}",
            "192.168.1.\u{ad}1",
            "printer.loc\u{ad}al",
            "local\u{ad}host",
            "local\u{ad}host:8080",
            // Mixed scripts and plain IDN names.
            "ex\u{430}mple.com",
            "\u{62f}\u{627}\u{646}\u{644}\u{648}\u{62f}.ir",
            "[::1\u{ff11}]",
            "example.com:\u{ff18}\u{ff10}",
        ] {
            assert!(refused(host), "{host:?}");
        }
    }

    #[test]
    fn malformed_punycode_labels_are_refused() {
        for host in [
            "xn--127-.0.0.xn--1-",
            "a.xn--localhost-",
            "xn--.com",
            "XN--LOCALHOST-.example.com",
        ] {
            assert!(refused(host), "{host:?}");
        }
    }
}
