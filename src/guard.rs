//! Outbound guard for addresses typed in by users.
//!
//! A signed-in user can point Digent at any public site, but not at this PC, the
//! office network or a cloud metadata address. Checked on the address itself, on
//! every redirect, and on the resolved IP.

use anyhow::{bail, Result};
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use url::{Host, Url};

pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => is_public_v4(v),
        IpAddr::V6(v) => {
            if let Some(m) = v.to_ipv4_mapped() {
                return is_public_v4(m);
            }
            let s = v.segments();
            !(v.is_loopback()
                || v.is_unspecified()
                || v.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00
                || (s[0] & 0xffc0) == 0xfe80
                // NAT64 and 6to4 can wrap a private IPv4 address.
                || (s[0] == 0x64 && s[1] == 0xff9b)
                || s[0] == 0x2002)
        }
    }
}

fn is_public_v4(v: Ipv4Addr) -> bool {
    let o = v.octets();
    !(v.is_private()
        || v.is_loopback()
        || v.is_link_local()
        || v.is_unspecified()
        || v.is_broadcast()
        || v.is_multicast()
        || v.is_documentation()
        || o[0] == 0
        || o[0] >= 240
        || (o[0] == 100 && (64..128).contains(&o[1]))
        || (o[0] == 192 && o[1] == 0 && o[2] == 0)
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19)))
}

/// Checks a URL before it is fetched.
pub fn check_url(u: &Url, allow_private: bool) -> Result<()> {
    if !matches!(u.scheme(), "http" | "https") {
        bail!("only http and https addresses are allowed");
    }
    if !u.username().is_empty() || u.password().is_some() {
        bail!("the address must not contain a user name or password");
    }
    if allow_private {
        return Ok(());
    }
    if !matches!(u.port_or_known_default(), Some(80 | 443 | 8080 | 8443)) {
        bail!("only the usual web ports are allowed (80, 443, 8080, 8443)");
    }
    let refused = "this address is on this PC or a private network, which Digent does not read";
    match u.host() {
        Some(Host::Ipv4(ip)) if !is_public_ip(ip.into()) => bail!(refused),
        Some(Host::Ipv6(ip)) if !is_public_ip(ip.into()) => bail!(refused),
        Some(Host::Domain(d)) => {
            let d = d.trim_end_matches('.').to_lowercase();
            let local = d == "localhost"
                || [".localhost", ".local", ".internal", ".lan", ".home.arpa", ".corp", ".intranet"].iter().any(|s| d.ends_with(s))
                || !d.contains('.');
            if local {
                bail!(refused);
            }
        }
        None => bail!("the address has no host"),
        _ => {}
    }
    Ok(())
}

/// Redirects are followed only to addresses that pass the same check.
pub fn redirect_policy(allow_private: bool) -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(move |a| {
        if a.previous().len() >= 8 {
            return a.error("too many redirects");
        }
        match check_url(a.url(), allow_private) {
            Ok(()) => a.follow(),
            Err(e) => a.error(format!("redirect refused: {e}")),
        }
    })
}

/// Drops private addresses from DNS answers, so a public name cannot point inside.
/// The office's own proxy, if one is configured, may be private.
pub struct PublicResolver {
    proxy_hosts: Vec<String>,
}

impl PublicResolver {
    pub fn from_env() -> Self {
        let proxy_hosts = ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"]
            .iter()
            .filter_map(|k| std::env::var(k).ok())
            .filter_map(|v| Url::parse(&v).ok().or_else(|| Url::parse(&format!("http://{v}")).ok()))
            .filter_map(|u| u.host_str().map(str::to_lowercase))
            .collect();
        Self { proxy_hosts }
    }
}

impl Resolve for PublicResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_string();
        let trusted = self.proxy_hosts.contains(&host.to_lowercase());
        Box::pin(async move {
            let all: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
            let ok: Vec<SocketAddr> = all.into_iter().filter(|a| trusted || is_public_ip(a.ip())).collect();
            if ok.is_empty() {
                return Err(format!("{host} resolves only to private addresses, which Digent does not read").into());
            }
            Ok(Box::new(ok.into_iter()) as Addrs)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(u: &str) -> bool {
        check_url(&Url::parse(u).unwrap(), false).is_ok()
    }

    #[test]
    fn public_portals_pass() {
        assert!(ok("https://egazette.gov.in/"));
        assert!(ok("https://www.mca.gov.in/content/x.html"));
        assert!(ok("http://8.8.8.8/"));
    }

    #[test]
    fn inside_addresses_are_refused() {
        for u in [
            "http://127.0.0.1:8080/api/status",
            "http://localhost/",
            "http://10.0.0.5/",
            "http://192.168.1.1/",
            "http://172.16.4.4/",
            "http://169.254.169.254/latest/meta-data/",
            "http://metadata.google.internal/",
            "http://[::1]/",
            "http://[::ffff:10.0.0.1]/",
            "http://[fd00::1]/",
            "http://2130706433/",
            "http://0x7f.1/",
            "http://fileserver/",
            "http://user:pw@example.com/",
            "https://example.com:22/",
        ] {
            assert!(!ok(u), "{u} should be refused");
        }
        assert!(check_url(&Url::parse("http://127.0.0.1:9000/").unwrap(), true).is_ok());
        assert!(check_url(&Url::parse("ftp://example.com/").unwrap(), true).is_err());
    }

    #[tokio::test]
    async fn dns_answers_are_checked_too() {
        let r = PublicResolver { proxy_hosts: vec![] };
        assert!(r.resolve("localhost".parse().unwrap()).await.is_err());
        let r = PublicResolver { proxy_hosts: vec!["localhost".into()] };
        assert!(r.resolve("localhost".parse().unwrap()).await.is_ok());
    }
}
