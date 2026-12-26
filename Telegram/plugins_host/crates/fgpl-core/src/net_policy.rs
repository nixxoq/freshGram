use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedUrl {
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub local: bool,
}

/// Returns `true` when `ip` is loopback, private, link-local, or otherwise non-public.
#[must_use]
pub fn is_private_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_private_v4(v4),
        IpAddr::V6(v6) => is_private_v6(v6),
    }
}

fn is_private_v4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    v4.is_private()
        || v4.is_loopback()
        || v4.is_link_local()
        || v4.is_broadcast()
        || v4.is_documentation()
        || v4.is_unspecified()
        || v4.is_multicast()
        || (o[0] == 100 && (o[1] & 0xc0) == 64) // CGNAT 100.64.0.0/10
}

fn is_private_v6(v6: Ipv6Addr) -> bool {
    if let Some(v4) = v6.to_ipv4_mapped() {
        return is_private_v4(v4);
    }
    let seg = v6.segments();
    v6.is_loopback()
        || v6.is_unspecified()
        || v6.is_multicast()
        || (seg[0] & 0xfe00) == 0xfc00 // ULA fc00::/7
        || (seg[0] & 0xffc0) == 0xfe80 // link-local fe80::/10
}

#[must_use]
pub fn is_localhost_name(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    lower == "localhost"
        || lower.ends_with(".localhost")
        || lower == "127.0.0.1"
        || lower == "::1"
        || lower == "[::1]"
}

#[must_use]
pub fn local_port_allowed(port: u16, allowed_ranges: &[(i32, i32)]) -> bool {
    let p = i32::from(port);
    allowed_ranges.iter().any(|&(lo, hi)| p >= lo && p <= hi)
}

/// Parses and validates an HTTP(S)/WS(S) URL against SSRF and local-port policy.
pub fn validate_url(
    url: &str,
    allow_schemes: &[&str],
    local_ports: &[(i32, i32)],
) -> Result<ParsedUrl, String> {
    let (scheme_raw, rest) = url
        .split_once("://")
        .ok_or_else(|| "missing URL scheme".to_string())?;
    let scheme = scheme_raw.to_ascii_lowercase();
    if !allow_schemes.contains(&scheme.as_str()) {
        return Err(format!("disallowed scheme `{scheme}`"));
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err("invalid URL authority".to_string());
    }
    let default_port: u16 = match scheme.as_str() {
        "https" | "wss" => 443,
        _ => 80,
    };
    let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
        let (h, after) = bracketed
            .split_once(']')
            .ok_or_else(|| "unterminated IPv6 host".to_string())?;
        let port = if let Some(p) = after.strip_prefix(':') {
            p.parse::<u16>().map_err(|_| "invalid port".to_string())?
        } else {
            default_port
        };
        (h.to_string(), port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        let port = p.parse::<u16>().map_err(|_| "invalid port".to_string())?;
        (h.to_string(), port)
    } else {
        (authority.to_string(), default_port)
    };
    if host.is_empty() {
        return Err("empty host".to_string());
    }
    let local = is_localhost_name(&host);
    if local {
        if !local_port_allowed(port, local_ports) {
            return Err("local port is not permitted".to_string());
        }
    } else if let Ok(ip) = host.parse::<IpAddr>()
        && is_private_ip(ip)
    {
        return Err("private IP address is blocked".to_string());
    }
    Ok(ParsedUrl {
        scheme,
        host,
        port,
        local,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_private_and_checks_local_ports() {
        assert!(validate_url("https://169.254.169.254/latest", &["https"], &[]).is_err());
        assert!(validate_url("http://127.0.0.1:8080/api", &["http"], &[]).is_err());
        assert!(validate_url("http://127.0.0.1:8080/api", &["http"], &[(8000, 8100)]).is_ok());
        assert!(validate_url("https://api.example.com/v1", &["https"], &[]).is_ok());
    }
}
