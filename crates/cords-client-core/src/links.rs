//! Bounded website titles for opted-in clients. Never share the server session.
use anyhow::{Context, Result, ensure};
use reqwest::{Client, Url, header};
use std::{net::Ipv4Addr, time::Duration};

const LIMIT: usize = 64 * 1024;
const DEADLINE: Duration = Duration::from_secs(8);

#[must_use]
pub fn candidate(text: &str) -> Option<&str> {
    text.split_whitespace().find(|s| parse(s).is_some())
}

fn parse(raw: &str) -> Option<Url> {
    let tail = raw.strip_prefix("https://")?;
    if raw.len() > 2048
        || !tail
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~/".contains(&b))
    {
        return None;
    }
    let host = tail.split('/').next()?;
    if host.len() > 253
        || !host.contains('.')
        || host.split('.').any(|l| {
            l.is_empty()
                || l.len() > 63
                || l.starts_with('-')
                || l.ends_with('-')
                || l.starts_with("xn--")
                || l.contains(['_', '~'])
        })
    {
        return None;
    }
    if [
        "local",
        "localhost",
        "internal",
        "lan",
        "home",
        "arpa",
        "onion",
        "invalid",
        "test",
    ]
    .contains(&host.rsplit('.').next()?)
    {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    (url.domain() == Some(host) && (url.as_str() == raw || url.as_str() == format!("{raw}/")))
        .then_some(url)
}

fn permitted(ip: Ipv4Addr) -> bool {
    !ip.is_private()
        && !ip.is_loopback()
        && !ip.is_link_local()
        && !ip.is_documentation()
        && !matches!(
            ip.octets(),
            [0 | 224..=255, ..]
                | [100, 64..=127, ..]
                | [192, 0, 0, _]
                | [192, 88, 99, _]
                | [198, 18 | 19, ..]
        )
}

fn title(bytes: &[u8]) -> Result<String> {
    ensure!(bytes.len() <= LIMIT, "Page exceeds the preview size limit");
    let html = std::str::from_utf8(bytes).context("This page is not UTF-8")?;
    let lower = html.to_ascii_lowercase();
    let start = lower.find("<title>").context("No simple page title")? + 7;
    let len = lower[start..]
        .find("</title>")
        .context("Incomplete page title")?;
    let text = html[start..start + len].trim();
    ensure!(
        !text.is_empty()
            && text.chars().count() <= 200
            && !text.chars().any(|c| c.is_control()
                || matches!(c,'<'|'>'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')),
        "Unsupported page title"
    );
    Ok(text.to_owned())
}

/// Only static explanations may cross the UI boundary. A network error
/// can include the full URL or server-controlled text.
///
/// # Errors
/// Rejects changed consent targets, non-public destinations, unsuccessful
/// HTTPS connections and responses outside the preview policy.
pub async fn fetch(body: &str, approved: &str) -> Result<String, &'static str> {
    if candidate(body) != Some(approved) {
        return Err("Message link changed");
    }
    let url = parse(approved).ok_or("Unsupported link")?;
    tokio::time::timeout(DEADLINE, async {
        let host = url.domain().ok_or("Missing website name")?;
        // No DNS search suffixes or fallback to unchecked answers.
        let absolute = format!("{host}.");
        let mut selected = None;
        for addr in tokio::net::lookup_host((absolute.as_str(), 443))
            .await
            .map_err(|_| "Website lookup failed")?
        {
            if let std::net::SocketAddr::V4(v4) = addr {
                if !permitted(*v4.ip()) {
                    return Err("Non-public destination blocked");
                }
                selected.get_or_insert(addr);
            }
        }
        let addr = selected.ok_or("No public IPv4 address")?;
        request(Client::builder(), url, addr).await
    })
    .await
    .map_err(|_| "Website preview timed out")?
}

fn request_failure(error: &reqwest::Error) -> &'static str {
    if error.is_timeout() {
        return "Website preview timed out";
    }
    if !error.is_connect() {
        return "Website request failed";
    }
    // Classify only concrete causes. Never expose a raw transport error,
    // certificate subject, address, or URL in a title card.
    let mut cause = std::error::Error::source(error);
    while let Some(e) = cause {
        if let Some(rustls::Error::InvalidCertificate(_)) = e.downcast_ref::<rustls::Error>() {
            return "Website certificate rejected";
        }
        if let Some(io) = e.downcast_ref::<std::io::Error>() {
            if io.kind() == std::io::ErrorKind::ConnectionRefused {
                return "Website connection refused";
            }
            if let Some(inner) = io.get_ref() {
                cause = Some(inner);
                continue;
            }
        }
        cause = e.source();
    }
    "Secure connection failed"
}

// Only fetch can supply a destination in production. The test supplies its own
// local TLS root and socket to exercise response handling without public traffic.
async fn request(
    builder: reqwest::ClientBuilder,
    url: Url,
    addr: std::net::SocketAddr,
) -> Result<String, &'static str> {
    let host = url.domain().ok_or("Missing website name")?;
    let client = builder
        .no_gzip()
        .no_brotli()
        .no_zstd()
        .no_deflate()
        .no_proxy()
        .https_only(true)
        .timeout(DEADLINE)
        .redirect(reqwest::redirect::Policy::none())
        .resolve(host, addr)
        .build()
        .map_err(|_| "Website preview unavailable")?;
    let mut response = client
        .get(url)
        .header(header::ACCEPT, "text/html")
        .header(header::ACCEPT_ENCODING, "identity")
        .send()
        .await
        .map_err(|e| request_failure(&e))?;
    if response.remote_addr() != Some(addr) {
        return Err("Unexpected website address");
    }
    if response.status().is_redirection() {
        return Err("Website redirects are blocked");
    }
    if response.status() != reqwest::StatusCode::OK {
        return Err("Website did not return a page");
    }
    if !response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("text/html"))
        || response.headers().contains_key(header::CONTENT_ENCODING)
    {
        return Err("Unsupported website response type");
    }
    if response.content_length().is_some_and(|n| n > LIMIT as u64) {
        return Err("Page exceeds the preview size limit");
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Website response interrupted")?
    {
        if chunk.len() > LIMIT - bytes.len() {
            return Err("Page exceeds the preview size limit");
        }
        bytes.extend_from_slice(&chunk);
    }
    title(&bytes).map_err(|_| "No supported title on this page")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn narrow_link_policy() -> Result<()> {
        assert_eq!(
            candidate("see https://example.org/path now"),
            Some("https://example.org/path")
        );
        for url in [
            "http://example.org",
            "https://example.org?x",
            "https://example.org/#id",
            "https://example.org:8080",
            "https://user@example.org",
            "https://example.org/%00",
            "https://127.1",
            "https://2130706433",
            "https://[::1]",
            "https://example.local",
            "https://example.org/../secret",
            "https://example.org\\@evil.org",
            "https://xn--invalid.org",
        ] {
            assert_eq!(candidate(url), None, "{url}");
        }
        for ip in [
            "0.0.0.0",
            "10.0.0.1",
            "127.0.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "192.168.1.1",
            "172.20.1.2",
            "198.18.0.1",
            "224.1.1.1",
            "255.255.255.255",
        ] {
            assert!(!permitted(ip.parse()?));
        }
        assert!(permitted(Ipv4Addr::new(1, 1, 1, 1)));
        Ok(())
    }
    #[test]
    fn bounded_inert_titles_only() -> Result<()> {
        assert_eq!(
            title(b"<TITLE>Title</TITLE><script>ignored()</script>")?,
            "Title"
        );
        for data in [
            b"<title><b>X</b></title>".as_slice(),
            b"<title>X",
            b"<title>\xff</title>",
            &vec![0; LIMIT + 1],
        ] {
            assert!(title(data).is_err());
        }
        Ok(())
    }
    #[tokio::test]
    async fn approval_must_still_match() {
        assert_eq!(
            fetch("https://example.org", "https://example.com").await,
            Err("Message link changed")
        );
    }

    #[tokio::test]
    async fn local_tls_responses_are_bounded_and_never_followed() -> Result<()> {
        use rustls::pki_types::PrivatePkcs8KeyDer;
        use std::sync::Arc;
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
        let identity = rcgen::generate_simple_self_signed(["preview.example.org".into()])?;
        let tls = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(
            vec![identity.cert.der().clone()],
            PrivatePkcs8KeyDer::from(identity.signing_key.serialize_der()).into(),
        )?;
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(tls));
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let addr = socket.local_addr()?;
        let url = Url::parse(&format!("https://preview.example.org:{}/post", addr.port()))?;
        // This private TLS identity is not trusted by the website client.
        // Exercise the actual stack without issuing any public request.
        let serve = async {
            let (stream, _) = socket.accept().await?;
            ensure!(
                acceptor.accept(stream).await.is_err(),
                "unexpected TLS trust"
            );
            Ok::<_, anyhow::Error>(())
        };
        let call = request(Client::builder(), url.clone(), addr);
        let (result, served) =
            tokio::time::timeout(DEADLINE, async { tokio::join!(call, serve) }).await?;
        served?;
        assert_eq!(result.as_deref(), Err(&"Website certificate rejected"));
        let root = reqwest::Certificate::from_der(identity.cert.der())?;
        for (response, expected) in [
            (
                "200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<title>Local title</title><script>never()</script>",
                "Local title",
            ),
            ("403 Forbidden\r\n\r\n", "did not return a page"),
            (
                "200 OK\r\nContent-Type: text/html\r\n\r\nnot a title",
                "No supported title",
            ),
            (
                "302 Found\r\nLocation: /another\r\n\r\n",
                "redirects are blocked",
            ),
            (
                "200 OK\r\nContent-Type: image/png\r\n\r\n",
                "Unsupported website",
            ),
            (
                "200 OK\r\nContent-Type: text/html\r\nContent-Length: 65537\r\n\r\n",
                "size limit",
            ),
        ] {
            let serve = async {
                let (stream, _) = socket.accept().await?;
                let mut stream = acceptor.accept(stream).await?;
                let mut reader = tokio::io::BufReader::new(&mut stream);
                let mut headers = String::new();
                while !headers.ends_with("\r\n\r\n") {
                    ensure!(
                        reader.read_line(&mut headers).await? > 0,
                        "Incomplete request"
                    );
                }
                assert!(headers.starts_with("GET /post HTTP/1.1"));
                assert!(
                    headers
                        .to_ascii_lowercase()
                        .contains("accept-encoding: identity")
                );
                for forbidden in ["referer:", "cookie:", "authorization:"] {
                    assert!(!headers.to_ascii_lowercase().contains(forbidden));
                }
                stream
                    .write_all(format!("HTTP/1.1 {response}").as_bytes())
                    .await?;
                stream.shutdown().await?;
                Ok::<_, anyhow::Error>(())
            };
            let call = request(
                Client::builder().add_root_certificate(root.clone()),
                url.clone(),
                addr,
            );
            let (result, served) =
                tokio::time::timeout(DEADLINE, async { tokio::join!(call, serve) }).await?;
            served?;
            match result {
                Ok(title) => assert_eq!(title, expected),
                Err(err) => assert!(err.contains(expected), "{err}"),
            }
        }
        Ok(())
    }
}
