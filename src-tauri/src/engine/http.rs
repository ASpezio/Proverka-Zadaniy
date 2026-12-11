//! HTTP-клиент. В приложении используется реализация на `ureq` (HTTPS для облака),
//! здесь — интерфейс и простая реализация на std (только http://) для тестов
//! и для локальных моделей, если ureq недоступен.

use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const CANCELLED: &str = "Остановлено";

pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

/// Ответ без обработки: код, заголовки (имена в нижнем регистре), байты тела.
pub struct RawResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Страница, открытая во встроенном браузере (с JavaScript).
pub struct RenderedPage {
    pub title: String,
    pub text: String,
}

pub trait HttpClient: Send + Sync {
    fn cancelled(&self) -> bool { false }
    /// Открыть страницу в скрытом окне браузера (WebView2) и вернуть видимый текст.
    /// Нужен для сайтов с защитой от роботов и страниц, которые рисует JavaScript.
    fn render_page(&self, url: &str, timeout_s: u64) -> Result<RenderedPage, String> {
        let _ = (url, timeout_s);
        Err("встроенный браузер здесь недоступен".into())
    }
    /// GET без переходов по переадресации (их проверяет вызывающий), тело — не больше `max_bytes`.
    fn get_raw(&self, url: &str, headers: &[(String, String)], max_bytes: usize, timeout_s: u64) -> Result<RawResponse, String> {
        let _ = (url, headers, max_bytes, timeout_s);
        Err("открытие ссылок здесь недоступно".into())
    }
    fn request(&self, method: &str, url: &str, headers: &[(String, String)], body: Option<&str>, timeout_s: u64) -> Result<HttpResponse, String>;
    fn request_cancellable(&self, method: &str, url: &str, headers: &[(String, String)], body: Option<&str>, timeout_s: u64, cancel: &AtomicBool) -> Result<HttpResponse, String> {
        if cancel.load(Ordering::Acquire) {
            return Err(CANCELLED.into());
        }
        let response = self.request(method, url, headers, body, timeout_s);
        if cancel.load(Ordering::Acquire) { Err(CANCELLED.into()) } else { response }
    }
    /// Скачать файл (с переходами по redirect) потоком на диск; progress(получено, всего).
    fn download(&self, _url: &str, _dest: &std::path::Path, _progress: &dyn Fn(u64, u64)) -> Result<u64, String> {
        Err("скачивание файлов здесь недоступно".into())
    }
}

pub struct CancellableHttp<'a> {
    pub http: &'a dyn HttpClient,
    pub cancel: &'a AtomicBool,
}

impl HttpClient for CancellableHttp<'_> {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    fn request(&self, method: &str, url: &str, headers: &[(String, String)], body: Option<&str>, timeout_s: u64) -> Result<HttpResponse, String> {
        self.http.request_cancellable(method, url, headers, body, timeout_s, self.cancel)
    }

    fn get_raw(&self, url: &str, headers: &[(String, String)], max_bytes: usize, timeout_s: u64) -> Result<RawResponse, String> {
        if self.cancelled() { return Err(CANCELLED.into()); }
        let response = self.http.get_raw(url, headers, max_bytes, timeout_s);
        if self.cancelled() { Err(CANCELLED.into()) } else { response }
    }

    fn render_page(&self, url: &str, timeout_s: u64) -> Result<RenderedPage, String> {
        if self.cancelled() { return Err(CANCELLED.into()); }
        let response = self.http.render_page(url, timeout_s);
        if self.cancelled() { Err(CANCELLED.into()) } else { response }
    }
}

/// Простейший клиент HTTP/1.1 без TLS.
pub struct StdHttp;

impl HttpClient for StdHttp {
    fn get_raw(&self, url: &str, headers: &[(String, String)], max_bytes: usize, timeout_s: u64) -> Result<RawResponse, String> {
        let rest = url.strip_prefix("http://").ok_or_else(|| "HTTPS недоступен во встроенном клиенте".to_string())?;
        let (hostport, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, "/"),
        };
        let addr = if hostport.contains(':') { hostport.to_string() } else { format!("{}:80", hostport) };
        let sock = addr.to_socket_addrs().map_err(|e| format!("адрес {}: {}", addr, e))?.next().ok_or_else(|| format!("не удалось найти {}", addr))?;
        let mut s = TcpStream::connect_timeout(&sock, Duration::from_secs(5)).map_err(|e| format!("нет соединения с {}: {}", addr, e))?;
        s.set_read_timeout(Some(Duration::from_secs(timeout_s.max(1)))).ok();
        let mut req = format!("GET {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nAccept: */*\r\n", path, hostport);
        for (k, v) in headers {
            req.push_str(&format!("{}: {}\r\n", k, v));
        }
        req.push_str("\r\n");
        s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
        let mut raw = Vec::new();
        s.take(max_bytes as u64 + 65536).read_to_end(&mut raw).map_err(|e| format!("чтение ответа: {}", e))?;
        let sep = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or("некорректный HTTP-ответ")?;
        let head = String::from_utf8_lossy(&raw[..sep]).to_string();
        let mut body = raw[sep + 4..].to_vec();
        let status: u16 = head.split_whitespace().nth(1).and_then(|x| x.parse().ok()).unwrap_or(0);
        let headers: Vec<(String, String)> = head.lines().skip(1).filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_string())).collect();
        if head.to_lowercase().contains("transfer-encoding: chunked") {
            body = dechunk(&body);
        }
        Ok(RawResponse { status, headers, body })
    }

    fn request(&self, method: &str, url: &str, headers: &[(String, String)], body: Option<&str>, timeout_s: u64) -> Result<HttpResponse, String> {
        self.request_cancellable(method, url, headers, body, timeout_s, &AtomicBool::new(false))
    }

    fn request_cancellable(&self, method: &str, url: &str, headers: &[(String, String)], body: Option<&str>, timeout_s: u64, cancel: &AtomicBool) -> Result<HttpResponse, String> {
        if cancel.load(Ordering::Acquire) {
            return Err(CANCELLED.into());
        }
        let rest = url.strip_prefix("http://").ok_or_else(|| "HTTPS недоступен во встроенном клиенте".to_string())?;
        let (hostport, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, "/"),
        };
        let addr = if hostport.contains(':') { hostport.to_string() } else { format!("{}:80", hostport) };
        let sock = addr
            .to_socket_addrs()
            .map_err(|e| format!("адрес {}: {}", addr, e))?
            .next()
            .ok_or_else(|| format!("не удалось найти {}", addr))?;
        let mut s = TcpStream::connect_timeout(&sock, Duration::from_secs(5)).map_err(|e| format!("нет соединения с {}: {}", addr, e))?;
        let interval = Some(Duration::from_millis(100));
        s.set_read_timeout(interval).map_err(|e| e.to_string())?;
        s.set_write_timeout(interval).map_err(|e| e.to_string())?;
        let b = body.unwrap_or("");
        let mut req = format!("{} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nAccept: */*\r\n", method, path, hostport);
        for (k, v) in headers {
            req.push_str(&format!("{}: {}\r\n", k, v));
        }
        if body.is_some() {
            req.push_str(&format!("Content-Length: {}\r\n", b.len()));
        }
        req.push_str("\r\n");
        let deadline = Instant::now() + Duration::from_secs(timeout_s.clamp(1, 86_400));
        for mut bytes in [req.as_bytes(), b.as_bytes()] {
            while !bytes.is_empty() {
                let n = request_io(cancel, deadline, || s.write(bytes))?;
                if n == 0 {
                    return Err("обрыв соединения при отправке запроса".into());
                }
                bytes = &bytes[n..];
            }
        }
        let mut raw = Vec::new();
        let mut buf = [0; 8192];
        loop {
            let n = request_io(cancel, deadline, || s.read(&mut buf))?;
            if n == 0 { break; }
            raw.extend_from_slice(&buf[..n]);
        }
        let sep = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or("некорректный HTTP-ответ")?;
        let head = String::from_utf8_lossy(&raw[..sep]).to_string();
        let mut body_bytes = raw[sep + 4..].to_vec();
        let status: u16 = head.split_whitespace().nth(1).and_then(|x| x.parse().ok()).unwrap_or(0);
        if head.to_lowercase().contains("transfer-encoding: chunked") {
            body_bytes = dechunk(&body_bytes);
        }
        Ok(HttpResponse { status, body: String::from_utf8_lossy(&body_bytes).into_owned() })
    }
}

fn request_io(cancel: &AtomicBool, deadline: Instant, mut io: impl FnMut() -> io::Result<usize>) -> Result<usize, String> {
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err(CANCELLED.into());
        }
        if Instant::now() >= deadline {
            return Err("таймаут HTTP-запроса".into());
        }
        match io() {
            Ok(n) => return Ok(n),
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) => {}
            Err(e) => return Err(format!("обрыв соединения: {}", e)),
        }
    }
}

fn dechunk(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let Some(le) = b[i..].windows(2).position(|w| w == b"\r\n") else { break };
        let line = String::from_utf8_lossy(&b[i..i + le]).to_string();
        let size = usize::from_str_radix(line.split(';').next().unwrap_or("0").trim(), 16).unwrap_or(0);
        i += le + 2;
        if size == 0 {
            break;
        }
        let end = i.saturating_add(size).min(b.len());
        out.extend_from_slice(&b[i..end]);
        i = end + 2;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_closes_socket_while_waiting_for_server() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/wait", listener.local_addr().unwrap());
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let worker = std::thread::spawn(move || StdHttp.request_cancellable("GET", &url, &[], None, 5, &flag));
        let (mut peer, _) = listener.accept().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut buf = [0; 1024];
        let n = peer.read(&mut buf).unwrap();
        assert!(buf[..n].starts_with(b"GET /wait "));
        cancel.store(true, Ordering::Release);
        assert_eq!(peer.read(&mut buf).unwrap(), 0);
        assert_eq!(worker.join().unwrap().err().as_deref(), Some(CANCELLED));
    }
}
