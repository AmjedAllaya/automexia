//! HTTPS with the system's certificate checks and proxy, to GitHub only.
//!
//! Redirects are followed here, one at a time, so every address is checked before
//! it is contacted.

use std::io::{self, Read, Write};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use automexia_update::protocol::MAX_RETRY_SECONDS;
use ureq::http::{header, HeaderMap, Response, StatusCode, Uri};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, Body};

use crate::check::{Fetch, FetchError};

/// GitHub's API, its download addresses and the two hosts downloads redirect to.
const HOSTS: [&str; 4] = [
    "api.github.com",
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];
const MAX_REDIRECTS: usize = 3;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// One request, from name lookup to the last byte.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// One package download, which is far larger than any other answer.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// The only identifying data a check sends: version, operating system, processor.
pub fn user_agent() -> String {
    format!(
        "Automexia/{} ({}; {})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
    )
}

/// The network implementation of [`Fetch`].
pub struct Https {
    agent: Agent,
    allowed: fn(&Uri) -> bool,
}

impl Https {
    /// Uses the proxy from the environment, or on Windows the one in Internet
    /// Settings.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let config = Agent::config_builder()
            .https_only(true)
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_global(Some(REQUEST_TIMEOUT));
        Self {
            agent: agent(config),
            allowed: github_over_https,
        }
    }
}

fn agent(config: ureq::config::ConfigBuilder<ureq::typestate::AgentScope>) -> Agent {
    // rustls deprecates its ring provider because it has no post-quantum key
    // exchange. That protects secrets from later decryption, and a check has none:
    // it reads public files whose integrity comes from their signature. The other
    // provider would add a C library and another licence to every build.
    #[expect(deprecated, reason = "a check sends no secret; see above")]
    let provider = rustls::crypto::ring::default_provider();
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(provider))
        .build();
    config
        .tls_config(tls)
        .user_agent(user_agent())
        .max_redirects(0)
        .http_status_as_error(false)
        .build()
        .into()
}

fn github_over_https(uri: &Uri) -> bool {
    // The whole authority has to be a listed host, with at most the standard
    // port, so user names and unreadable ports are refused too.
    uri.scheme_str() == Some("https")
        && uri.authority().is_some_and(|authority| {
            let authority = authority.as_str();
            let name = authority.strip_suffix(":443").unwrap_or(authority);
            HOSTS.iter().any(|host| name.eq_ignore_ascii_case(host))
        })
}

impl Https {
    /// The successful answer for `url`, after following allowed redirects.
    fn answer(
        &self,
        url: &str,
        timeout: Option<Duration>,
    ) -> Result<Response<Body>, FetchError> {
        let mut uri: Uri = url.parse().map_err(|_| FetchError::Refused)?;
        for _ in 0..=MAX_REDIRECTS {
            if !(self.allowed)(&uri) {
                return Err(FetchError::Refused);
            }
            let mut request = self.agent.get(uri.clone());
            if timeout.is_some() {
                request = request.config().timeout_global(timeout).build();
            }
            let response = request.call().map_err(classify)?;
            let status = response.status();
            if status.is_redirection() {
                uri = redirect_target(&uri, response.headers())?;
            } else if status == StatusCode::OK {
                return Ok(response);
            } else {
                return Err(refusal(status, response.headers(), SystemTime::now()));
            }
        }
        Err(FetchError::Refused)
    }
}

impl Fetch for Https {
    fn get(&self, url: &str, limit: usize) -> Result<Vec<u8>, FetchError> {
        read(self.answer(url, None)?, limit)
    }

    fn download(
        &self,
        url: &str,
        limit: u64,
        sink: &mut dyn Write,
    ) -> Result<(), FetchError> {
        let mut response = self.answer(url, Some(DOWNLOAD_TIMEOUT))?;
        let mut body = response.body_mut().with_config().limit(limit).reader();
        let mut buffer = [0; 64 * 1024];
        loop {
            let read = match body.read(&mut buffer) {
                Ok(0) => return Ok(()),
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(classify(error.into())),
            };
            sink.write_all(buffer.get(..read).unwrap_or_default())
                .map_err(|_| FetchError::Storage)?;
        }
    }
}

/// The next address: an absolute one, or a path on the host that answered.
fn redirect_target(from: &Uri, headers: &HeaderMap) -> Result<Uri, FetchError> {
    let location = headers
        .get(header::LOCATION)
        .and_then(|value| value.to_str().ok())
        .ok_or(FetchError::Refused)?;
    let target = if location.starts_with('/') && !location.starts_with("//") {
        match (from.scheme_str(), from.authority()) {
            (Some(scheme), Some(authority)) => {
                format!("{scheme}://{authority}{location}")
            }
            _ => return Err(FetchError::Refused),
        }
    } else {
        location.to_owned()
    };
    target.parse().map_err(|_| FetchError::Refused)
}

fn read(mut response: Response<Body>, limit: usize) -> Result<Vec<u8>, FetchError> {
    response
        .body_mut()
        .with_config()
        .limit(limit as u64)
        .read_to_vec()
        .map_err(classify)
}

/// GitHub answers 429, or 403 with no requests left, when asked too often.
fn refusal(status: StatusCode, headers: &HeaderMap, now: SystemTime) -> FetchError {
    let number = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
    };
    let limited = status == StatusCode::TOO_MANY_REQUESTS
        || (status == StatusCode::FORBIDDEN
            && (headers.contains_key("retry-after")
                || number("x-ratelimit-remaining") == Some(0)));
    if !limited {
        return FetchError::Status(status.as_u16());
    }
    let retry_after_seconds = number("retry-after")
        .or_else(|| {
            let now = now.duration_since(UNIX_EPOCH).ok()?.as_secs();
            number("x-ratelimit-reset").map(|reset| reset.saturating_sub(now))
        })
        .map(|seconds| seconds.min(MAX_RETRY_SECONDS));
    FetchError::RateLimited {
        retry_after_seconds,
    }
}

fn classify(error: ureq::Error) -> FetchError {
    match error {
        ureq::Error::Rustls(_) | ureq::Error::Tls(_) | ureq::Error::Pem(_) => {
            FetchError::UntrustedConnection
        }
        // A handshake failure can arrive wrapped in the socket's error.
        ureq::Error::Io(error)
            if error
                .get_ref()
                .is_some_and(|inner| inner.is::<rustls::Error>()) =>
        {
            FetchError::UntrustedConnection
        }
        ureq::Error::Io(_)
        | ureq::Error::Timeout(_)
        | ureq::Error::HostNotFound
        | ureq::Error::ConnectionFailed
        | ureq::Error::ConnectProxyFailed(_)
        | ureq::Error::InvalidProxyUrl => FetchError::Unreachable,
        ureq::Error::BodyExceedsLimit(_) => FetchError::TooLarge,
        _ => FetchError::Refused,
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::mpsc::{channel, Receiver};
    use std::thread;

    use super::*;

    /// A plain-HTTP server on the loopback interface that answers each
    /// connection with the next response and reports the request it saw.
    fn serve(responses: Vec<String>) -> (String, Receiver<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (seen, requests) = channel();
        thread::spawn(move || {
            for response in responses {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let head: Vec<String> = BufReader::new(stream.try_clone().unwrap())
                    .lines()
                    .map_while(Result::ok)
                    .take_while(|line| !line.is_empty())
                    .collect();
                let _ = seen.send(head);
                let _ = stream.write_all(response.as_bytes());
            }
        });
        (base, requests)
    }

    fn response(status: &str, headers: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n{body}",
            body.len()
        )
    }

    fn loopback(uri: &Uri) -> bool {
        uri.scheme_str() == Some("http") && uri.host() == Some("127.0.0.1")
    }

    /// The production settings except for plain HTTP, loopback and no proxy.
    fn client(timeout: Duration) -> Https {
        let config = Agent::config_builder()
            .proxy(None)
            .timeout_global(Some(timeout));
        Https {
            agent: agent(config),
            allowed: loopback,
        }
    }

    fn get(responses: Vec<String>, limit: usize) -> Result<Vec<u8>, FetchError> {
        let (base, _requests) = serve(responses);
        client(Duration::from_secs(10)).get(&format!("{base}/file"), limit)
    }

    #[test]
    fn a_request_carries_nothing_but_the_stated_headers() {
        let (base, requests) = serve(vec![response("200 OK", "", "ok")]);
        let body = client(Duration::from_secs(10))
            .get(&format!("{base}/file?per_page=10"), 16)
            .unwrap();
        assert_eq!(body, b"ok");

        let head = requests.recv().unwrap();
        assert_eq!(head[0], "GET /file?per_page=10 HTTP/1.1");
        let mut headers: Vec<String> = head[1..]
            .iter()
            .map(|line| line.to_ascii_lowercase())
            .collect();
        headers.sort();
        let agent = user_agent().to_ascii_lowercase();
        assert_eq!(
            headers,
            [
                "accept: */*".to_owned(),
                format!("host: {}", base.trim_start_matches("http://")),
                format!("user-agent: {agent}"),
            ]
        );
    }

    #[test]
    fn the_user_agent_is_version_system_and_processor() {
        let expected = format!(
            "Automexia/{} ({}; {})",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        assert_eq!(user_agent(), expected);
        assert!(automexia_update::Version::parse(env!("CARGO_PKG_VERSION")).is_ok());
    }

    #[test]
    fn allowed_redirects_are_followed_with_the_same_headers() {
        let (base, requests) = serve(vec![
            response("302 Found", "Location: /next\r\n", ""),
            response("200 OK", "", "moved"),
        ]);
        let body = client(Duration::from_secs(10))
            .get(&format!("{base}/first"), 16)
            .unwrap();
        assert_eq!(body, b"moved");
        assert_eq!(requests.recv().unwrap()[0], "GET /first HTTP/1.1");
        let second = requests.recv().unwrap();
        assert_eq!(second[0], "GET /next HTTP/1.1");
        assert_eq!(second.len(), 4, "{second:?}");
    }

    #[test]
    fn redirects_elsewhere_or_without_end_are_refused() {
        for location in [
            "http://updates.example.invalid/file",
            "https://127.0.0.1/file",
            "//updates.example.invalid/file",
            "file:///etc/passwd",
        ] {
            let headers = format!("Location: {location}\r\n");
            let answer = response("302 Found", &headers, "");
            assert_eq!(
                get(vec![answer], 16),
                Err(FetchError::Refused),
                "{location}"
            );
        }
        let without_location = response("302 Found", "", "");
        assert_eq!(get(vec![without_location], 16), Err(FetchError::Refused));
        let again = response("302 Found", "Location: /again\r\n", "");
        assert_eq!(
            get(vec![again; MAX_REDIRECTS + 1], 16),
            Err(FetchError::Refused)
        );
    }

    #[test]
    fn a_body_may_reach_the_limit_but_not_pass_it() {
        let answer = response("200 OK", "", "12345678");
        assert_eq!(get(vec![answer.clone()], 8).unwrap(), b"12345678");
        assert_eq!(get(vec![answer], 7), Err(FetchError::TooLarge));
        // A server that does not say how much it will send is bounded as well.
        let endless = "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n123456789";
        assert_eq!(get(vec![endless.to_owned()], 8), Err(FetchError::TooLarge));
    }

    #[test]
    fn a_download_streams_up_to_the_limit_and_follows_redirects() {
        let download = |responses: Vec<String>, limit| {
            let (base, _requests) = serve(responses);
            let mut sink = Vec::new();
            client(Duration::from_secs(10))
                .download(&format!("{base}/package"), limit, &mut sink)
                .map(|()| sink)
        };
        let moved = response("302 Found", "Location: /elsewhere\r\n", "");
        let answer = response("200 OK", "", "12345678");
        assert_eq!(
            download(vec![moved, answer.clone()], 8).unwrap(),
            b"12345678"
        );
        assert_eq!(download(vec![answer], 7), Err(FetchError::TooLarge));
        let endless = "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n123456789";
        assert_eq!(
            download(vec![endless.to_owned()], 8),
            Err(FetchError::TooLarge)
        );
        let missing = response("404 Not Found", "", "no");
        assert_eq!(download(vec![missing], 8), Err(FetchError::Status(404)));
    }

    #[test]
    fn a_sink_that_cannot_take_the_bytes_is_a_storage_failure() {
        struct Full;
        impl Write for Full {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::ErrorKind::StorageFull.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let (base, _requests) = serve(vec![response("200 OK", "", "data")]);
        assert_eq!(
            client(Duration::from_secs(10)).download(
                &format!("{base}/package"),
                16,
                &mut Full
            ),
            Err(FetchError::Storage)
        );
    }

    #[test]
    fn error_statuses_are_told_apart() {
        let answer = |status, headers| get(vec![response(status, headers, "no")], 16);
        assert_eq!(
            answer("429 Too Many Requests", "Retry-After: 30\r\n"),
            Err(FetchError::RateLimited {
                retry_after_seconds: Some(30)
            })
        );
        assert_eq!(
            answer("403 Forbidden", "X-RateLimit-Remaining: 0\r\n"),
            Err(FetchError::RateLimited {
                retry_after_seconds: None
            })
        );
        assert_eq!(answer("403 Forbidden", ""), Err(FetchError::Status(403)));
        assert_eq!(answer("404 Not Found", ""), Err(FetchError::Status(404)));
        assert_eq!(answer("503 Unavailable", ""), Err(FetchError::Status(503)));
    }

    #[test]
    fn the_wait_comes_from_the_reset_time_and_is_capped() {
        let now = UNIX_EPOCH + Duration::from_secs(1_000);
        let wait = |reset: &str| {
            let mut headers = HeaderMap::new();
            headers.insert("x-ratelimit-remaining", "0".parse().unwrap());
            headers.insert("x-ratelimit-reset", reset.parse().unwrap());
            refusal(StatusCode::FORBIDDEN, &headers, now)
        };
        let limited = |seconds| FetchError::RateLimited {
            retry_after_seconds: seconds,
        };
        assert_eq!(wait("1090"), limited(Some(90)));
        assert_eq!(wait("900"), limited(Some(0)));
        assert_eq!(wait("99999999999"), limited(Some(MAX_RETRY_SECONDS)));
        assert_eq!(wait("soon"), limited(None));
    }

    #[test]
    fn no_connection_and_no_answer_are_unreachable() {
        let closed = {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            format!("http://{}/file", listener.local_addr().unwrap())
        };
        assert_eq!(
            client(Duration::from_secs(10)).get(&closed, 16),
            Err(FetchError::Unreachable)
        );
        let silent = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/file", silent.local_addr().unwrap());
        assert_eq!(
            client(Duration::from_millis(300)).get(&url, 16),
            Err(FetchError::Unreachable)
        );
        drop(silent);
    }

    #[test]
    fn only_github_over_https_is_contacted() {
        let allowed = |text: &str| github_over_https(&text.parse().unwrap());
        for host in HOSTS {
            assert!(allowed(&format!("https://{host}/path")));
            assert!(allowed(&format!("https://{host}:443/path")));
        }
        for text in [
            "http://github.com/path",
            "https://github.com:8443/path",
            "https://user@github.com/path",
            "https://github.com:99999/path",
            "https://github.com./path",
            "https://github.com.example.invalid/path",
            "https://example.invalid/github.com",
            "https://gist.github.com/path",
            "https://raw.githubusercontent.com/path",
            "/path",
        ] {
            assert!(!allowed(text), "{text}");
        }
        assert_eq!(
            Https::new().get("http://api.github.com/", 16),
            Err(FetchError::Refused)
        );
    }

    #[test]
    fn certificate_failures_are_their_own_kind() {
        let handshake =
            rustls::Error::InvalidCertificate(rustls::CertificateError::UnknownIssuer);
        assert_eq!(
            classify(ureq::Error::Rustls(handshake.clone())),
            FetchError::UntrustedConnection
        );
        let wrapped = std::io::Error::other(handshake);
        assert_eq!(
            classify(ureq::Error::Io(wrapped)),
            FetchError::UntrustedConnection
        );
        assert_eq!(classify(ureq::Error::TooManyRedirects), FetchError::Refused);
    }
}
