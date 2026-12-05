use crate::error::{Error, Result};
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::HeaderMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

const V4: [(Ipv4Addr, u32); 11] = [
    (Ipv4Addr::new(0, 0, 0, 0), 8),
    (Ipv4Addr::new(10, 0, 0, 0), 8),
    (Ipv4Addr::new(100, 64, 0, 0), 10),
    (Ipv4Addr::new(127, 0, 0, 0), 8),
    (Ipv4Addr::new(169, 254, 0, 0), 16),
    (Ipv4Addr::new(172, 16, 0, 0), 12),
    (Ipv4Addr::new(192, 0, 0, 0), 24),
    (Ipv4Addr::new(192, 168, 0, 0), 16),
    (Ipv4Addr::new(198, 18, 0, 0), 15),
    (Ipv4Addr::new(224, 0, 0, 0), 4),
    (Ipv4Addr::new(240, 0, 0, 0), 4),
];

const V6: [(Ipv6Addr, u32); 6] = [
    (Ipv6Addr::UNSPECIFIED, 128),
    (Ipv6Addr::LOCALHOST, 128),
    (Ipv6Addr::new(0x64, 0xff9b, 0, 0, 0, 0, 0, 0), 96),
    (Ipv6Addr::new(0xfc00, 0, 0, 0, 0, 0, 0, 0), 7),
    (Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 0), 10),
    (Ipv6Addr::new(0xff00, 0, 0, 0, 0, 0, 0, 0), 8),
];

fn in_v4(addr: Ipv4Addr) -> bool {
    let a = u32::from(addr);
    V4.iter().any(|(net, prefix)| {
        let mask = if *prefix == 0 {
            0
        } else {
            u32::MAX << (32 - prefix)
        };
        a & mask == u32::from(*net) & mask
    })
}

fn in_v6(addr: Ipv6Addr) -> bool {
    if let Some(v4) = addr.to_ipv4_mapped() {
        return in_v4(v4);
    }
    let a = u128::from(addr);
    V6.iter().any(|(net, prefix)| {
        let mask = if *prefix == 0 {
            0
        } else {
            u128::MAX << (128 - prefix)
        };
        a & mask == u128::from(*net) & mask
    })
}

pub fn is_private_address(address: &str) -> bool {
    match address.parse::<IpAddr>() {
        Ok(IpAddr::V4(a)) => in_v4(a),
        Ok(IpAddr::V6(a)) => in_v6(a),
        Err(_) => true,
    }
}

fn private_error(host: &str) -> Error {
    Error::new(format!(
        "Refusing to download from {host}: it is a private or local address"
    ))
}

struct PublicResolver {
    block_private: bool,
}

impl Resolve for PublicResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_string();
        let block_private = self.block_private;
        Box::pin(async move {
            let found: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> {
                    Box::new(std::io::Error::new(
                        e.kind(),
                        format!("getaddrinfo ENOTFOUND {host}"),
                    ))
                })?
                .collect();
            if block_private
                && (found.is_empty()
                    || found
                        .iter()
                        .any(|a| is_private_address(&a.ip().to_string())))
            {
                return Err(
                    Box::new(private_error(&host)) as Box<dyn std::error::Error + Send + Sync>
                );
            }
            Ok(Box::new(found.into_iter()) as Addrs)
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DownloadOptions {
    pub max_bytes: u64,
    pub idle_timeout_ms: u64,
    pub block_private: bool,
}

pub struct Downloaded {
    pub data: Vec<u8>,
    pub headers: HeaderMap,
}

async fn source_message(e: &reqwest::Error, url: &url::Url) -> String {
    let mut cur: Option<&(dyn std::error::Error + 'static)> = Some(e);
    while let Some(err) = cur {
        if let Some(inner) = err.downcast_ref::<Error>() {
            return inner.message.clone();
        }
        if let Some(io) = err.downcast_ref::<std::io::Error>() {
            let text = io.to_string();
            if text.starts_with("getaddrinfo") {
                return text;
            }
            let code = match io.kind() {
                std::io::ErrorKind::ConnectionRefused => "ECONNREFUSED",
                std::io::ErrorKind::ConnectionReset => "ECONNRESET",
                std::io::ErrorKind::TimedOut => "ETIMEDOUT",
                _ => "",
            };
            if !code.is_empty() {
                return match dialed(url).await {
                    Some(address) => format!("connect {code} {address}"),
                    None => format!("connect {code}"),
                };
            }
        }
        cur = err.source();
    }
    e.to_string()
}

async fn dialed(url: &url::Url) -> Option<String> {
    let host = url
        .host_str()?
        .trim_start_matches('[')
        .trim_end_matches(']');
    let port = url.port_or_known_default()?;
    let ip = match host.parse::<IpAddr>() {
        Ok(ip) => ip,
        Err(_) => {
            let mut found = tokio::net::lookup_host((host, port)).await.ok()?;
            let first = found.next()?;
            if found.next().is_some() {
                return None;
            }
            first.ip()
        }
    };
    Some(format!("{ip}:{port}"))
}

pub async fn download_url(url: &url::Url, opts: DownloadOptions) -> Result<Downloaded> {
    let host = url
        .host_str()
        .unwrap_or("")
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_string();
    if opts.block_private && host.parse::<IpAddr>().is_ok() && is_private_address(&host) {
        return Err(private_error(&host));
    }
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut builder = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none());
    #[cfg(target_os = "linux")]
    {
        builder = builder.tcp_user_timeout(None::<Duration>);
    }
    builder = builder.dns_resolver(Arc::new(PublicResolver {
        block_private: opts.block_private,
    }));
    let client = builder.build().map_err(|e| Error::new(e.to_string()))?;
    let too_large = || {
        Error::new(format!(
            "File too large: more than {} bytes",
            opts.max_bytes
        ))
    };
    let idle = Duration::from_millis(opts.idle_timeout_ms);
    let idle_error = || {
        Error::new(format!(
            "Download timed out after {}ms without data",
            opts.idle_timeout_ms
        ))
    };
    let timed = opts.idle_timeout_ms > 0;
    let send = client
        .get(url.as_str())
        .header("User-Agent", "paperless-mcp")
        .header("Accept", "*/*")
        .send();
    let mut res = if timed {
        match tokio::time::timeout(idle, send).await {
            Ok(r) => match r {
                Ok(r) => r,
                Err(e) => return Err(Error::new(source_message(&e, url).await)),
            },
            Err(_) => return Err(idle_error()),
        }
    } else {
        match send.await {
            Ok(r) => r,
            Err(e) => return Err(Error::new(source_message(&e, url).await)),
        }
    };
    let status = res.status();
    if !status.is_success() {
        return Err(Error::new(
            format!(
                "Failed to download: {} {}",
                status.as_u16(),
                status.canonical_reason().unwrap_or("")
            )
            .trim()
            .to_string(),
        ));
    }
    let declared = res
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<f64>().ok());
    if declared.map(|n| n > opts.max_bytes as f64).unwrap_or(false) {
        return Err(too_large());
    }
    let headers = res.headers().clone();
    let mut data = Vec::new();
    loop {
        let next = if timed {
            match tokio::time::timeout(idle, res.chunk()).await {
                Ok(c) => c,
                Err(_) => return Err(idle_error()),
            }
        } else {
            res.chunk().await
        };
        let next = match next {
            Ok(c) => c,
            Err(e) => return Err(Error::new(source_message(&e, url).await)),
        };
        match next {
            Some(chunk) => {
                if (data.len() + chunk.len()) as u64 > opts.max_bytes {
                    return Err(too_large());
                }
                data.extend_from_slice(&chunk);
            }
            None => break,
        }
    }
    Ok(Downloaded { data, headers })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_addresses() {
        for a in [
            "127.0.0.1",
            "10.1.2.3",
            "169.254.169.254",
            "192.168.0.1",
            "172.16.5.5",
            "100.64.0.1",
            "0.0.0.0",
            "::1",
            "::",
            "fe80::1",
            "fd00::1",
            "::ffff:127.0.0.1",
            "ff02::1",
            "not-an-ip",
        ] {
            assert!(is_private_address(a), "{a}");
        }
        for a in [
            "8.8.8.8",
            "1.1.1.1",
            "172.32.0.1",
            "2606:4700::1111",
            "192.0.2.1",
        ] {
            assert!(!is_private_address(a), "{a}");
        }
    }
}
