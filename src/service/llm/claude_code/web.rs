//! What the CLI's own web tools may do. A turn can allow `WebSearch` and `WebFetch` (and no other
//! tool of the CLI's). Search sends a query to the search service; fetch reaches a page, so the
//! address is checked first: only http and https, and never this computer or a private network,
//! where a page could be the app's own server or something the user never meant to expose.
//! The name is read, not resolved: a public name that points at a private address is not caught
//! here (the CLI asks again when a fetch redirects to another host).

use std::net::{Ipv4Addr, Ipv6Addr};

/// The CLI's names for its web tools.
pub const WEB_SEARCH: &str = "WebSearch";
pub const WEB_FETCH: &str = "WebFetch";

/// What `--tools` is given when web tools are on.
pub const TOOLS_ARG: &str = "WebSearch,WebFetch";

const DENIED: &str = "DegenView does not let the co-pilot fetch that address: ";

/// Whether the co-pilot may fetch `url`; the error is what the model is told.
pub fn check_fetch_url(url: &str) -> Result<(), String> {
    let url = url.trim();
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| format!("{DENIED}it is not an http or https address."))?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return Err(format!(
            "{DENIED}only http and https addresses are allowed."
        ));
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host_port = authority.rsplit('@').next().unwrap_or_default();
    let host = if let Some(inner) = host_port.strip_prefix('[') {
        inner.split(']').next().unwrap_or_default()
    } else {
        host_port.split(':').next().unwrap_or_default()
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return Err(format!("{DENIED}it names no host."));
    }
    let private = || {
        Err(format!(
            "{DENIED}it is on this computer or a private network."
        ))
    };
    if let Ok(ip) = host.parse::<Ipv6Addr>() {
        return if v6_private(&ip) { private() } else { Ok(()) };
    }
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        return if v4_private(&ip) { private() } else { Ok(()) };
    }
    let last = host.rsplit('.').next().unwrap_or_default();
    // 2130706433, 0x7f.1 and the like are addresses in disguise.
    let disguised = last.chars().all(|c| c.is_ascii_digit()) || last.starts_with("0x");
    let local_name = !host.contains('.')
        || [
            "localhost",
            "local",
            "internal",
            "lan",
            "localdomain",
            "home",
            "corp",
        ]
        .contains(&last);
    if disguised || local_name {
        return private();
    }
    Ok(())
}

fn v4_private(ip: &Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || a == 0
        || (a == 100 && (64..128).contains(&b))
}

fn v6_private(ip: &Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return v4_private(&v4);
    }
    let first = ip.segments()[0];
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || first & 0xfe00 == 0xfc00
        || first & 0xffc0 == 0xfe80
}
