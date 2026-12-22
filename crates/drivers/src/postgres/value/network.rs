//! Network addresses.

pub(super) fn inet(raw: &[u8], cidr_type: bool) -> Option<String> {
    let (&family, rest) = raw.split_first()?;
    let (&bits, rest) = rest.split_first()?;
    let (&is_cidr, rest) = rest.split_first()?;
    let (&count, address) = rest.split_first()?;
    if usize::from(count) != address.len() {
        return None;
    }
    let (text, max) = match (family, address.len()) {
        (2, 4) => (
            std::net::Ipv4Addr::new(address[0], address[1], address[2], address[3]).to_string(),
            32,
        ),
        (3, 16) => (
            std::net::Ipv6Addr::from(<[u8; 16]>::try_from(address).ok()?).to_string(),
            128,
        ),
        _ => return None,
    };
    if bits > max {
        return None;
    }
    Some(if cidr_type || is_cidr != 0 || bits != max {
        format!("{text}/{bits}")
    } else {
        text
    })
}

pub(super) fn macaddr(raw: &[u8], size: usize) -> Option<String> {
    (raw.len() == size).then(|| {
        raw.iter()
            .map(|b| format!("{b:02x}"))
            .collect::<Vec<_>>()
            .join(":")
    })
}
