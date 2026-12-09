//! The `fetch` tool. Pages are untrusted and the host can reach metadata and the Lambda runtime API,
//! so every hop is checked: scheme, port, DNS result (all addresses), and the connection is pinned to
//! the checked address (no second DNS lookup, so no rebinding). Redirects are followed by hand, max 3,
//! each re-checked. Size, time and content-type caps apply.
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use url::Url;

pub const MAX_BODY: usize = 1024 * 1024;
pub const MAX_REDIRECTS: usize = 3;
pub const TIMEOUT: Duration = Duration::from_secs(10);
/// What the model sees of one page.
pub const MAX_TEXT_CHARS: usize = 20_000;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum FetchError {
    #[error("blocked: {0}")]
    Blocked(String),
    #[error("fetch failed: {0}")]
    Failed(String),
}

fn v4_blocked(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || (o[0] == 100 && (o[1] & 0xc0) == 64) // 100.64/10 CGNAT
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // 192.0.0/24
        || (o[0] == 198 && (o[1] & 0xfe) == 18) // 198.18/15
        || (o[0] == 192 && o[1] == 88 && o[2] == 99) // 192.88.99/24 6to4 relay anycast
        || o[0] >= 240
        || o[0] == 0
}

fn v6_blocked(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
        return true;
    }
    if (s[0] & 0xfe00) == 0xfc00 || (s[0] & 0xffc0) == 0xfe80 {
        return true; // fc00::/7 unique local (includes fd00:ec2::254), fe80::/10 link local
    }
    let embedded = |a: u16, b: u16| Ipv4Addr::new((a >> 8) as u8, a as u8, (b >> 8) as u8, b as u8);
    if let Some(v4) = ip.to_ipv4_mapped() {
        return v4_blocked(v4);
    }
    // ::/96 (compatible), 64:ff9b::/96 (NAT64), 2002::/16 (6to4): judge by the embedded IPv4.
    if s[..6] == [0; 6] {
        return v4_blocked(embedded(s[6], s[7]));
    }
    if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        return v4_blocked(embedded(s[6], s[7]));
    }
    if s[0] == 0x2002 {
        return v4_blocked(embedded(s[1], s[2]));
    }
    // 64:ff9b:1::/48 local-use NAT64 and 2001::/32 Teredo tunnel to arbitrary IPv4 hosts: refuse outright.
    (s[..3] == [0x64, 0xff9b, 1]) || (s[0] == 0x2001 && s[1] == 0)
}

pub fn is_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v4_blocked(v),
        IpAddr::V6(v) => v6_blocked(v),
    }
}

/// Scheme, userinfo and port rules. Returns the effective port.
pub fn check_url(u: &Url) -> Result<u16, FetchError> {
    let blocked = |m: &str| Err(FetchError::Blocked(m.into()));
    if !matches!(u.scheme(), "http" | "https") {
        return blocked("only http and https are allowed");
    }
    if !u.username().is_empty() || u.password().is_some() {
        return blocked("credentials in URL");
    }
    if u.host_str().is_none() {
        return blocked("no host");
    }
    let port = u.port_or_known_default().unwrap_or(0);
    if port != 80 && port != 443 {
        return blocked("only ports 80 and 443 are allowed");
    }
    Ok(port)
}

#[async_trait::async_trait]
pub trait Resolver: Send + Sync {
    async fn resolve(&self, host: &str, port: u16) -> std::io::Result<Vec<IpAddr>>;
}

pub struct SystemResolver;

#[async_trait::async_trait]
impl Resolver for SystemResolver {
    async fn resolve(&self, host: &str, port: u16) -> std::io::Result<Vec<IpAddr>> {
        Ok(tokio::net::lookup_host((host, port))
            .await?
            .map(|a| a.ip())
            .collect())
    }
}

/// Check the URL and resolve it. Every resolved address must be allowed. Returns the address to pin.
pub async fn resolve_checked(resolver: &dyn Resolver, u: &Url) -> Result<SocketAddr, FetchError> {
    let port = check_url(u)?;
    let ips: Vec<IpAddr> = match u.host() {
        Some(url::Host::Ipv4(a)) => vec![IpAddr::V4(a)],
        Some(url::Host::Ipv6(a)) => vec![IpAddr::V6(a)],
        Some(url::Host::Domain(d)) => tokio::time::timeout(TIMEOUT, resolver.resolve(d, port))
            .await
            .map_err(|_| FetchError::Failed("dns timeout".into()))?
            .map_err(|e| FetchError::Failed(format!("dns: {e}")))?,
        None => vec![],
    };
    if ips.is_empty() {
        return Err(FetchError::Failed("host did not resolve".into()));
    }
    if ips.iter().any(|ip| is_blocked_ip(*ip)) {
        return Err(FetchError::Blocked(
            "address is private, loopback, link-local or metadata".into(),
        ));
    }
    Ok(SocketAddr::new(ips[0], port))
}

pub struct RawResponse {
    pub status: u16,
    pub location: Option<String>,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
}

/// One HTTP GET, no redirects, connected to `addr`.
#[async_trait::async_trait]
pub trait Transport: Send + Sync {
    async fn get(&self, url: &Url, addr: SocketAddr) -> Result<RawResponse, FetchError>;
}

pub struct ReqwestTransport;

#[async_trait::async_trait]
impl Transport for ReqwestTransport {
    async fn get(&self, url: &Url, addr: SocketAddr) -> Result<RawResponse, FetchError> {
        let fail = |e: reqwest::Error| FetchError::Failed(e.to_string());
        let mut b = reqwest::Client::builder()
            // HTTP(S)_PROXY from the environment must never route around the checked, pinned address.
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .timeout(TIMEOUT)
            .user_agent("Mozilla/5.0 (compatible; Adventure SketchResearch/0.1)");
        if let Some(url::Host::Domain(d)) = url.host() {
            b = b.resolve(d, addr);
        }
        let mut resp = b
            .build()
            .map_err(fail)?
            .get(url.as_str())
            .header("Accept", "text/html,text/plain,application/json")
            .send()
            .await
            .map_err(fail)?;
        let header = |n: &str| {
            resp.headers()
                .get(n)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
        };
        let (status, location, content_type) = (
            resp.status().as_u16(),
            header("location"),
            header("content-type"),
        );
        let mut body = Vec::new();
        if !(300..400).contains(&status) {
            while let Some(c) = resp.chunk().await.map_err(fail)? {
                body.extend_from_slice(&c);
                if body.len() > MAX_BODY {
                    return Err(FetchError::Failed("response larger than 1 MB".into()));
                }
            }
        }
        Ok(RawResponse {
            status,
            location,
            content_type,
            body,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub final_url: String,
    pub text: String,
}

#[async_trait::async_trait]
pub trait Fetcher: Send + Sync {
    async fn fetch(&self, url: &str) -> Result<Page, FetchError>;
}

pub struct SafeFetcher {
    resolver: Arc<dyn Resolver>,
    transport: Arc<dyn Transport>,
}

impl SafeFetcher {
    pub fn new(resolver: Arc<dyn Resolver>, transport: Arc<dyn Transport>) -> Self {
        Self {
            resolver,
            transport,
        }
    }
    pub fn system() -> Self {
        Self::new(Arc::new(SystemResolver), Arc::new(ReqwestTransport))
    }
}

fn text_type(ct: &Option<String>) -> bool {
    let ct = ct.as_deref().unwrap_or("text/plain").to_ascii_lowercase();
    ct.starts_with("text/")
        || ct.starts_with("application/json")
        || ct.starts_with("application/xhtml+xml")
        || ct.starts_with("application/xml")
}

#[async_trait::async_trait]
impl Fetcher for SafeFetcher {
    async fn fetch(&self, url: &str) -> Result<Page, FetchError> {
        let mut cur = Url::parse(url).map_err(|_| FetchError::Blocked("not a valid URL".into()))?;
        for _ in 0..=MAX_REDIRECTS {
            let addr = resolve_checked(self.resolver.as_ref(), &cur).await?;
            let r = self.transport.get(&cur, addr).await?;
            if (300..400).contains(&r.status) {
                let loc = r
                    .location
                    .ok_or_else(|| FetchError::Failed("redirect without location".into()))?;
                cur = cur
                    .join(&loc)
                    .map_err(|_| FetchError::Blocked("bad redirect target".into()))?;
                continue;
            }
            if !(200..300).contains(&r.status) {
                return Err(FetchError::Failed(format!("http {}", r.status)));
            }
            if !text_type(&r.content_type) {
                return Err(FetchError::Failed("not a text content type".into()));
            }
            let raw = String::from_utf8_lossy(&r.body);
            let is_html = r
                .content_type
                .as_deref()
                .is_none_or(|c| c.to_ascii_lowercase().contains("html"));
            let text = if is_html {
                html_to_text(&raw)
            } else {
                raw.to_string()
            };
            return Ok(Page {
                final_url: cur.to_string(),
                text: text.chars().take(MAX_TEXT_CHARS).collect(),
            });
        }
        Err(FetchError::Failed("too many redirects".into()))
    }
}

/// Crude tag stripper: drops script/style/head content and tags, collapses whitespace.
/// shortcut: not a real HTML parser, good enough for model input; replace with `scraper` if pages come out noisy.
pub fn html_to_text(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len() / 2);
    let (mut i, bytes) = (0, html.as_bytes());
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let skip = ["script", "style", "head", "noscript", "svg"]
                .iter()
                .find(|t| lower[i + 1..].starts_with(*t));
            if let Some(t) = skip {
                let close = format!("</{t}");
                i = lower[i..].find(&close).map_or(bytes.len(), |p| i + p);
            }
            i = html[i..].find('>').map_or(bytes.len(), |p| i + p + 1);
            out.push(' ');
        } else {
            let n = html[i..].find('<').map_or(bytes.len(), |p| i + p);
            out.push_str(&html[i..n]);
            i = n;
        }
    }
    let out = out
        .replace("&amp;", "&")
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'");
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn blocks_private_loopback_linklocal_metadata() {
        for s in [
            "10.1.2.3",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "127.0.0.1",
            "127.5.5.5",
            "169.254.169.254",
            "169.254.0.1",
            "0.0.0.0",
            "100.64.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::1",
            "::",
            "fc00::1",
            "fd00:ec2::254",
            "fe80::1",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
            "64:ff9b::a00:1",
            "2002:7f00:1::",
            "ff02::1",
            "2001::1",
            "2001:0:4136:e378:8000:63bf:3fff:fdd2",
            "64:ff9b:1::1",
            "64:ff9b:1:ffff::8.8.8.8",
            "192.88.99.1",
        ] {
            assert!(is_blocked_ip(ip(s)), "{s} should be blocked");
        }
    }

    #[test]
    fn allows_public_addresses() {
        for s in [
            "8.8.8.8",
            "1.1.1.1",
            "93.184.216.34",
            "172.32.0.1",
            "2606:4700:4700::1111",
            "::ffff:8.8.8.8",
            "2001:db9::1",
            "2001:1::1",
            "192.88.100.1",
        ] {
            assert!(!is_blocked_ip(ip(s)), "{s} should be allowed");
        }
    }

    #[test]
    fn url_rules() {
        let c = |s: &str| check_url(&Url::parse(s).unwrap());
        assert_eq!(c("http://a.example/"), Ok(80));
        assert_eq!(c("https://a.example/x"), Ok(443));
        assert!(c("file:///etc/passwd").is_err());
        assert!(c("ftp://a.example/").is_err());
        assert!(c("gopher://a.example/").is_err());
        assert!(c("http://a.example:9001/2018-06-01/runtime/invocation/next").is_err());
        assert!(c("http://a.example:8080/").is_err());
        assert!(c("https://user:pw@a.example/").is_err());
    }

    struct MapResolver(HashMap<String, Vec<IpAddr>>);
    #[async_trait::async_trait]
    impl Resolver for MapResolver {
        async fn resolve(&self, host: &str, _: u16) -> std::io::Result<Vec<IpAddr>> {
            self.0
                .get(host)
                .cloned()
                .ok_or_else(|| std::io::Error::other("nxdomain"))
        }
    }
    fn resolver(m: &[(&str, &[&str])]) -> Arc<MapResolver> {
        Arc::new(MapResolver(
            m.iter()
                .map(|(h, v)| (h.to_string(), v.iter().map(|s| ip(s)).collect()))
                .collect(),
        ))
    }

    struct Scripted(Mutex<Vec<RawResponse>>, Mutex<Vec<String>>);
    #[async_trait::async_trait]
    impl Transport for Scripted {
        async fn get(&self, url: &Url, _: SocketAddr) -> Result<RawResponse, FetchError> {
            self.1.lock().unwrap().push(url.to_string());
            Ok(self.0.lock().unwrap().remove(0))
        }
    }
    fn redirect(to: &str) -> RawResponse {
        RawResponse {
            status: 302,
            location: Some(to.into()),
            content_type: None,
            body: vec![],
        }
    }
    fn page(body: &str, ct: &str) -> RawResponse {
        RawResponse {
            status: 200,
            location: None,
            content_type: Some(ct.into()),
            body: body.as_bytes().to_vec(),
        }
    }
    fn fetcher(res: Arc<MapResolver>, script: Vec<RawResponse>) -> (SafeFetcher, Arc<Scripted>) {
        let t = Arc::new(Scripted(Mutex::new(script), Mutex::default()));
        (SafeFetcher::new(res, t.clone()), t)
    }

    #[tokio::test]
    async fn refuses_host_resolving_to_metadata_address() {
        let (f, t) = fetcher(resolver(&[("evil.example", &["169.254.169.254"])]), vec![]);
        assert!(matches!(
            f.fetch("http://evil.example/latest/meta-data/").await,
            Err(FetchError::Blocked(_))
        ));
        assert!(t.1.lock().unwrap().is_empty(), "no request may be sent");
    }

    #[tokio::test]
    async fn refuses_if_any_resolved_address_is_blocked() {
        let (f, _) = fetcher(
            resolver(&[("mixed.example", &["8.8.8.8", "10.0.0.5"])]),
            vec![],
        );
        assert!(f.fetch("https://mixed.example/").await.is_err());
    }

    #[tokio::test]
    async fn refuses_literal_ip_urls_and_bad_schemes() {
        let (f, _) = fetcher(resolver(&[]), vec![]);
        for u in [
            "http://169.254.169.254/",
            "http://127.0.0.1:9001/",
            "http://[::1]/",
            "http://[fd00:ec2::254]/",
            "file:///etc/passwd",
            "http://localhost/",
            "not a url",
        ] {
            assert!(f.fetch(u).await.is_err(), "{u}");
        }
    }

    #[tokio::test]
    async fn redirect_to_blocked_range_is_refused() {
        let res = resolver(&[
            ("ok.example", &["93.184.216.34"]),
            ("inner.example", &["10.0.0.9"]),
        ]);
        let (f, t) = fetcher(res, vec![redirect("http://inner.example/admin")]);
        assert!(matches!(
            f.fetch("https://ok.example/").await,
            Err(FetchError::Blocked(_))
        ));
        assert_eq!(
            t.1.lock().unwrap().len(),
            1,
            "only the first hop was requested"
        );
    }

    #[tokio::test]
    async fn redirect_to_literal_metadata_ip_is_refused() {
        let res = resolver(&[("ok.example", &["93.184.216.34"])]);
        let (f, _) = fetcher(res, vec![redirect("http://169.254.169.254/latest")]);
        assert!(matches!(
            f.fetch("https://ok.example/").await,
            Err(FetchError::Blocked(_))
        ));
    }

    #[tokio::test]
    async fn follows_at_most_three_redirects() {
        let res = resolver(&[("ok.example", &["93.184.216.34"])]);
        let four = (0..4).map(|i| redirect(&format!("/r{i}"))).collect();
        let (f, _) = fetcher(res.clone(), four);
        assert!(f.fetch("https://ok.example/").await.is_err());
        let three: Vec<_> = (0..3)
            .map(|i| redirect(&format!("/r{i}")))
            .chain([page("<p>done</p>", "text/html")])
            .collect();
        let (f, _) = fetcher(res, three);
        assert_eq!(f.fetch("https://ok.example/").await.unwrap().text, "done");
    }

    #[tokio::test]
    async fn rejects_non_text_and_error_status() {
        let res = resolver(&[("ok.example", &["93.184.216.34"])]);
        let (f, _) = fetcher(res.clone(), vec![page("PK", "application/zip")]);
        assert!(f.fetch("https://ok.example/a.zip").await.is_err());
        let (f, _) = fetcher(
            res,
            vec![RawResponse {
                status: 404,
                location: None,
                content_type: None,
                body: vec![],
            }],
        );
        assert!(f.fetch("https://ok.example/").await.is_err());
    }

    #[test]
    fn html_is_reduced_to_text() {
        let h = "<html><head><title>x</title></head><body><script>alert(1)</script><style>p{}</style><p>Cash &amp; cards</p> <b>ok</b></body></html>";
        assert_eq!(html_to_text(h), "Cash & cards ok");
    }

    #[tokio::test]
    async fn transport_caps_size_and_returns_text() {
        use wiremock::{matchers::path, Mock, MockServer, ResponseTemplate};
        let s = MockServer::start().await;
        Mock::given(path("/big"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_bytes(vec![b'a'; MAX_BODY + 10])
                    .insert_header("content-type", "text/plain"),
            )
            .mount(&s)
            .await;
        Mock::given(path("/ok"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string("hello")
                    .insert_header("content-type", "text/plain"),
            )
            .mount(&s)
            .await;
        let addr = *s.address();
        let t = ReqwestTransport;
        let ok = t
            .get(&Url::parse(&format!("http://{addr}/ok")).unwrap(), addr)
            .await
            .unwrap();
        assert_eq!(ok.body, b"hello");
        assert!(t
            .get(&Url::parse(&format!("http://{addr}/big")).unwrap(), addr)
            .await
            .is_err());
    }
}
