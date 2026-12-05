mod common;

use paperless_mcp::download::{download_url, is_private_address, DownloadOptions};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpSocket};
use url::Url;

const OPTIONS: DownloadOptions = DownloadOptions {
    max_bytes: 1000,
    idle_timeout_ms: 1000,
    block_private: false,
};

struct Origin {
    port: u16,
    hits: Arc<AtomicUsize>,
}

impl Origin {
    fn url(&self, host: &str) -> Url {
        Url::parse(&format!("http://{host}:{}/file.pdf", self.port)).unwrap()
    }
}

async fn serve(chunks: Vec<(u64, Vec<u8>)>) -> Origin {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let chunks = chunks.clone();
            let counter = counter.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 1024];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                counter.fetch_add(1, Ordering::SeqCst);
                for (delay, bytes) in chunks {
                    tokio::time::sleep(Duration::from_millis(delay)).await;
                    if stream.write_all(&bytes).await.is_err() {
                        return;
                    }
                    let _ = stream.flush().await;
                }
            });
        }
    });
    Origin { port, hits }
}

fn response(status: &str, headers: &str, body: &str) -> Vec<(u64, Vec<u8>)> {
    vec![(
        0,
        format!(
            "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes(),
    )]
}

#[test]
fn is_private_address_flags_loopback_private_link_local_and_mapped_addresses() {
    for a in [
        "127.0.0.1",
        "10.1.2.3",
        "172.16.0.1",
        "192.168.1.1",
        "169.254.169.254",
        "100.64.0.1",
        "0.0.0.0",
        "::1",
        "::",
        "fe80::1",
        "fd00::1",
        "::ffff:10.1.2.3",
        "::ffff:7f00:1",
        "not-an-ip",
    ] {
        assert!(is_private_address(a), "{a}");
    }
}

#[test]
fn is_private_address_allows_public_addresses() {
    for a in [
        "1.1.1.1",
        "93.184.216.34",
        "172.32.0.1",
        "2606:4700:4700::1111",
    ] {
        assert!(!is_private_address(a), "{a}");
    }
}

#[tokio::test]
async fn download_url_returns_the_body_and_headers() {
    let origin = serve(response(
        "200 OK",
        "Content-Type: application/pdf\r\n",
        "data",
    ))
    .await;
    let got = download_url(&origin.url("127.0.0.1"), OPTIONS)
        .await
        .unwrap();
    assert_eq!(String::from_utf8(got.data).unwrap(), "data");
    assert_eq!(got.headers["content-type"], "application/pdf");
}

#[tokio::test]
async fn download_url_refuses_private_literals_and_names_that_resolve_to_them_when_blocking() {
    let origin = serve(response("200 OK", "", "data")).await;
    let blocking = DownloadOptions {
        block_private: true,
        ..OPTIONS
    };
    let targets = [
        origin.url("127.0.0.1"),
        origin.url("localhost"),
        Url::parse("http://[::ffff:127.0.0.1]/x").unwrap(),
        Url::parse("http://2130706433/x").unwrap(),
    ];
    for target in targets {
        let err = match download_url(&target, blocking).await {
            Ok(_) => panic!("{target} was not refused"),
            Err(e) => e,
        };
        assert!(
            err.message.contains("private or local"),
            "{target}: {}",
            err.message
        );
    }
    assert_eq!(origin.hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn download_url_does_not_follow_redirects() {
    let origin = serve(response(
        "302 Found",
        "Location: http://169.254.169.254/\r\n",
        "",
    ))
    .await;
    let err = match download_url(&origin.url("127.0.0.1"), OPTIONS).await {
        Ok(_) => panic!("expected a failure"),
        Err(e) => e,
    };
    assert!(
        err.message.contains("Failed to download: 302"),
        "{}",
        err.message
    );
    assert_eq!(origin.hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn download_url_enforces_the_size_cap_on_a_declared_length() {
    let origin = serve(response("200 OK", "", &"x".repeat(2000))).await;
    let err = match download_url(&origin.url("127.0.0.1"), OPTIONS).await {
        Ok(_) => panic!("expected a failure"),
        Err(e) => e,
    };
    assert!(err.message.contains("File too large"), "{}", err.message);
}

#[tokio::test]
async fn download_url_enforces_the_size_cap_while_streaming_a_chunked_body() {
    let head = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
    let mut first = head.to_vec();
    first.extend_from_slice(format!("{:x}\r\n{}\r\n", 600, "x".repeat(600)).as_bytes());
    let second = format!("{:x}\r\n{}\r\n0\r\n\r\n", 600, "x".repeat(600)).into_bytes();
    let origin = serve(vec![(0, first), (10, second)]).await;
    let err = match download_url(&origin.url("127.0.0.1"), OPTIONS).await {
        Ok(_) => panic!("expected a failure"),
        Err(e) => e,
    };
    assert!(err.message.contains("File too large"), "{}", err.message);
}

#[tokio::test]
async fn download_url_times_out_when_the_server_stops_sending() {
    let head =
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n1\r\nx\r\n";
    let origin = serve(vec![(0, head.to_vec()), (30000, Vec::new())]).await;
    let err = match download_url(
        &origin.url("127.0.0.1"),
        DownloadOptions {
            idle_timeout_ms: 50,
            ..OPTIONS
        },
    )
    .await
    {
        Ok(_) => panic!("expected a timeout"),
        Err(e) => e,
    };
    assert!(
        err.message.contains("timed out after 50ms"),
        "{}",
        err.message
    );
}

#[tokio::test]
async fn download_url_reports_connection_and_lookup_failures_like_node() {
    let socket = TcpSocket::new_v4().unwrap();
    socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let port = socket.local_addr().unwrap().port();
    let refused = Url::parse(&format!("http://127.0.0.1:{port}/x")).unwrap();
    let err = download_url(&refused, OPTIONS).await.err().unwrap();
    assert_eq!(
        err.message,
        format!("connect ECONNREFUSED 127.0.0.1:{port}")
    );
    let missing = Url::parse("http://example.invalid:8080/x").unwrap();
    let err = download_url(&missing, OPTIONS).await.err().unwrap();
    assert_eq!(err.message, "getaddrinfo ENOTFOUND example.invalid");
    drop(socket);
}
