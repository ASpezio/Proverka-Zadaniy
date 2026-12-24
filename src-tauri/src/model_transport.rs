//! HTTP transport shared by model, document-link and speech requests. These clients
//! return redirects for the caller to validate; they never forward credentials.
use std::time::Duration;
use ureq::{http, Agent, Body};

pub(crate) fn agent(
    allow_env_proxy: bool,
    connect: u64,
    read: Option<u64>,
    write: Option<u64>,
    total: u64,
) -> Agent {
    let mut config = Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(connect)))
        .timeout_per_read(read.map(Duration::from_secs))
        .timeout_per_write(write.map(Duration::from_secs))
        .timeout_global(Some(Duration::from_secs(total)));
    // 3.x discovers the proxy by default. In 2.x only the callers that explicitly
    // used try_proxy_from_env(true) did so; never broaden that network route.
    if !allow_env_proxy {
        config = config.proxy(None);
    }
    config.build().into()
}

/// Construct exactly one request; a response with a non-2xx status is not a retry.
/// Preserve ureq 2's set-header semantics (last value wins, case-insensitively).
pub(crate) fn send(
    agent: &Agent,
    method: &str,
    url: &str,
    defaults: &[(&str, &str)],
    headers: &[(String, String)],
    body: Option<&[u8]>,
) -> Result<http::Response<Body>, String> {
    fn error(e: impl std::fmt::Display) -> String {
        e.to_string()
    }
    let mut builder = http::Request::builder().method(method).uri(url);
    let map = builder
        .headers_mut()
        .ok_or("Некорректный адрес или метод HTTP")?;
    for (name, value) in defaults
        .iter()
        .copied()
        .chain(headers.iter().map(|(k, v)| (k.as_str(), v.as_str())))
    {
        map.insert(
            http::HeaderName::from_bytes(name.as_bytes()).map_err(error)?,
            http::HeaderValue::from_bytes(value.as_bytes()).map_err(error)?,
        );
    }
    let result = match body {
        Some(bytes) => agent.run(builder.body(bytes).map_err(error)?),
        None => agent.run(builder.body(()).map_err(error)?),
    };
    result.map_err(error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };

    #[test]
    fn only_explicitly_enabled_routes_may_use_an_environment_proxy() {
        assert!(agent(false, 2, None, None, 4).config().proxy().is_none());
        assert_eq!(
            agent(true, 2, None, None, 4).config().proxy().is_some(),
            ureq::Proxy::try_from_env().is_some()
        );
    }

    #[test]
    fn model_client_keeps_redirect_and_error_body_and_does_not_retry() {
        for (code, status) in [(302, "Found"), (401, "Unauthorized")] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/", listener.local_addr().unwrap());
            let server = std::thread::spawn(move || {
                let (mut socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut raw = Vec::new();
                let mut byte = [0];
                while !raw.ends_with(b"\r\n\r\n") {
                    socket.read_exact(&mut byte).unwrap();
                    raw.push(byte[0]);
                }
                let mut data = [0; 3];
                socket.read_exact(&mut data).unwrap();
                assert_eq!(&data, b"abc");
                let h = String::from_utf8(raw).unwrap().to_lowercase();
                assert!(h.starts_with("post / http/1.1"));
                assert_eq!(h.matches("x-test:").count(), 1);
                assert!(h.contains("x-test: actual"));
                write!(socket, "HTTP/1.1 {code} {status}\r\nLocation: /must-not-follow\r\nSet-Cookie: a=1\r\nSet-Cookie: b=2\r\nContent-Length: 4\r\nConnection: close\r\n\r\nhint").unwrap();
            });
            let client = agent(false, 2, Some(2), Some(2), 4);
            assert!(client.config().proxy().is_none());
            let mut r = send(
                &client,
                "POST",
                &url,
                &[("X-Test", "default")],
                &[("x-test".into(), "actual".into())],
                Some(b"abc"),
            )
            .unwrap();
            assert_eq!(r.status().as_u16(), code);
            assert_eq!(r.headers().get_all("set-cookie").iter().count(), 2);
            assert_eq!(r.body_mut().read_to_string().unwrap(), "hint");
            server.join().unwrap();
        }
    }
}
