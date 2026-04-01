use base64::{engine::general_purpose, Engine as _};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestEnvelope {
    pub request_id: String,
    pub method: String,
    pub path_info: String,
    pub query_string: String,
    pub server_name: String,
    pub server_port: u16,
    pub scheme: String,
    pub remote_addr: String,
    pub headers: BTreeMap<String, String>,
    pub body_base64: String,
}

impl RequestEnvelope {
    pub fn body_bytes(&self) -> Result<Vec<u8>, RuntimeError> {
        general_purpose::STANDARD
            .decode(self.body_base64.as_bytes())
            .map_err(|err| RuntimeError::protocol(format!("invalid request body encoding: {err}")))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResponseEnvelope {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body_base64: String,
}

impl ResponseEnvelope {
    pub fn from_text(status: u16, content_type: &str, body: impl AsRef<[u8]>) -> Self {
        let mut headers = BTreeMap::new();
        headers.insert("content-type".to_string(), content_type.to_string());
        Self {
            status,
            headers,
            body_base64: general_purpose::STANDARD.encode(body.as_ref()),
        }
    }

    pub fn body_bytes(&self) -> Result<Vec<u8>, RuntimeError> {
        general_purpose::STANDARD
            .decode(self.body_base64.as_bytes())
            .map_err(|err| RuntimeError::protocol(format!("invalid response body encoding: {err}")))
    }
}

#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    pub ruby_command: PathBuf,
    pub bridge_script: PathBuf,
    pub config_ru: PathBuf,
    pub timeout: Duration,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            ruby_command: PathBuf::from("ruby"),
            bridge_script: PathBuf::from("lib/faar/bridge_worker.rb"),
            config_ru: PathBuf::from("config.ru"),
            timeout: Duration::from_secs(5),
        }
    }
}

#[derive(Debug)]
pub enum RuntimeError {
    Io(io::Error),
    Json(serde_json::Error),
    Protocol(String),
    WorkerExited(String),
    Timeout(Duration),
}

impl RuntimeError {
    pub fn protocol(message: impl Into<String>) -> Self {
        Self::Protocol(message.into())
    }

    pub fn worker_exited(message: impl Into<String>) -> Self {
        Self::WorkerExited(message.into())
    }
}

impl std::fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(err) => write!(f, "{err}"),
            Self::Json(err) => write!(f, "{err}"),
            Self::Protocol(message) => write!(f, "{message}"),
            Self::WorkerExited(message) => write!(f, "{message}"),
            Self::Timeout(duration) => write!(f, "worker timed out after {duration:?}"),
        }
    }
}

impl std::error::Error for RuntimeError {}

impl From<io::Error> for RuntimeError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<serde_json::Error> for RuntimeError {
    fn from(value: serde_json::Error) -> Self {
        Self::Json(value)
    }
}

pub struct CoreRuntime {
    config: RuntimeConfig,
    worker: Mutex<WorkerProcess>,
}

impl CoreRuntime {
    pub fn new(config: RuntimeConfig) -> Result<Self, RuntimeError> {
        let worker = WorkerProcess::spawn(&config)?;
        Ok(Self {
            config,
            worker: Mutex::new(worker),
        })
    }

    pub fn handle(&self, request: RequestEnvelope) -> ResponseEnvelope {
        let result = self
            .worker
            .lock()
            .expect("worker mutex poisoned")
            .handle(&request);

        match result {
            Ok(response) => response,
            Err(err) => {
                if let Ok(mut worker) = self.worker.lock() {
                    let _ = worker.restart(&self.config);
                }
                error_response(500, format!("{err}"))
            }
        }
    }
}

struct WorkerProcess {
    child: Arc<Mutex<Child>>,
    stdin: Arc<Mutex<ChildStdin>>,
    stdout: Arc<Mutex<BufReader<ChildStdout>>>,
    timeout: Duration,
}

impl WorkerProcess {
    fn spawn(config: &RuntimeConfig) -> Result<Self, RuntimeError> {
        let mut command = Command::new(&config.ruby_command);
        command
            .arg(&config.bridge_script)
            .arg(&config.config_ru)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());

        let mut child = command.spawn()?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| RuntimeError::protocol("failed to capture bridge stdin"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| RuntimeError::protocol("failed to capture bridge stdout"))?;

        Ok(Self {
            child: Arc::new(Mutex::new(child)),
            stdin: Arc::new(Mutex::new(stdin)),
            stdout: Arc::new(Mutex::new(BufReader::new(stdout))),
            timeout: config.timeout,
        })
    }

    fn restart(&mut self, config: &RuntimeConfig) -> Result<(), RuntimeError> {
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }

        let replacement = Self::spawn(config)?;
        self.child = replacement.child;
        self.stdin = replacement.stdin;
        self.stdout = replacement.stdout;
        Ok(())
    }

    fn handle(&mut self, request: &RequestEnvelope) -> Result<ResponseEnvelope, RuntimeError> {
        let payload = serde_json::to_string(request)?;
        {
            let mut stdin = self.stdin.lock().expect("bridge stdin mutex poisoned");
            stdin.write_all(payload.as_bytes())?;
            stdin.write_all(b"\n")?;
            stdin.flush()?;
        }

        let stdout = Arc::clone(&self.stdout);
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut line = String::new();
            let read_result = {
                let mut reader = stdout.lock().expect("bridge stdout mutex poisoned");
                reader.read_line(&mut line)
            };

            let message = match read_result {
                Ok(0) => Err(RuntimeError::worker_exited(
                    "bridge worker exited before returning a response",
                )),
                Ok(_) => Ok(line),
                Err(err) => Err(RuntimeError::Io(err)),
            };

            let _ = tx.send(message);
        });

        let line = match rx.recv_timeout(self.timeout()) {
            Ok(result) => result?,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.kill_worker()?;
                return Err(RuntimeError::Timeout(self.timeout()));
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                self.kill_worker()?;
                return Err(RuntimeError::worker_exited(
                    "bridge worker response channel disconnected",
                ));
            }
        };

        let response: ResponseEnvelope = serde_json::from_str(line.trim_end())?;
        Ok(response)
    }

    fn timeout(&self) -> Duration {
        self.timeout
    }

    fn kill_worker(&mut self) -> Result<(), RuntimeError> {
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
        Ok(())
    }
}

pub fn error_response(status: u16, message: impl AsRef<str>) -> ResponseEnvelope {
    ResponseEnvelope::from_text(status, "text/plain; charset=utf-8", message.as_ref())
}

pub fn normalize_path(raw_path: &str) -> String {
    let mut output = Vec::with_capacity(raw_path.len());
    let bytes = raw_path.as_bytes();
    let mut index = 0;

    while index < bytes.len() {
        match bytes[index] {
            b'%' if index + 2 < bytes.len() => {
                let hi = decode_hex(bytes[index + 1]);
                let lo = decode_hex(bytes[index + 2]);
                if let (Some(hi), Some(lo)) = (hi, lo) {
                    output.push((hi << 4) | lo);
                    index += 3;
                    continue;
                }
                output.push(bytes[index]);
            }
            byte => output.push(byte),
        }
        index += 1;
    }

    String::from_utf8_lossy(&output).into_owned()
}

fn decode_hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub fn read_http_request(
    stream: &mut TcpStream,
) -> Result<(String, BTreeMap<String, String>, Vec<u8>), RuntimeError> {
    let mut buffer = Vec::new();
    let mut header_end = None;
    let mut temp = [0_u8; 1024];

    while header_end.is_none() {
        let read = stream.read(&mut temp)?;
        if read == 0 {
            return Err(RuntimeError::protocol("client closed connection before sending a request"));
        }
        buffer.extend_from_slice(&temp[..read]);
        header_end = find_header_end(&buffer);
    }

    let header_end = header_end.expect("header end just checked");
    let (head, body) = buffer.split_at(header_end);
    let head_text = String::from_utf8_lossy(head).into_owned();
    let mut lines = head_text.split("\r\n");
    let request_line = lines
        .next()
        .ok_or_else(|| RuntimeError::protocol("missing request line"))?
        .to_string();
    let mut content_length = 0_usize;
    let mut headers = BTreeMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_lowercase(), value.trim().to_string());
        }
    }

    if let Some(value) = headers.get("content-length") {
        content_length = value.parse::<usize>().map_err(|err| {
            RuntimeError::protocol(format!("invalid Content-Length header: {err}"))
        })?;
    }

    let mut body_bytes = body.to_vec();
    while body_bytes.len() < content_length {
        let remaining = content_length - body_bytes.len();
        let mut chunk = vec![0_u8; remaining.min(4096)];
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            return Err(RuntimeError::protocol(
                "client closed connection before request body was complete",
            ));
        }
        body_bytes.extend_from_slice(&chunk[..read]);
    }

    Ok((request_line, headers, body_bytes))
}

fn find_header_end(buffer: &[u8]) -> Option<usize> {
    buffer
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map(|index| index + 4)
}

pub fn parse_http_request(
    request_line: &str,
    body: Vec<u8>,
    local_addr: std::net::SocketAddr,
    peer_addr: std::net::SocketAddr,
    raw_headers: &BTreeMap<String, String>,
) -> Result<RequestEnvelope, RuntimeError> {
    let mut parts = request_line.split_whitespace();
    let method = parts
        .next()
        .ok_or_else(|| RuntimeError::protocol("missing request method"))?
        .to_string();
    let target = parts
        .next()
        .ok_or_else(|| RuntimeError::protocol("missing request target"))?;
    let (path, query_string) = split_target(target);
    let scheme = raw_headers
        .get("x-forwarded-proto")
        .cloned()
        .unwrap_or_else(|| "http".to_string());
    let server_name = raw_headers
        .get("host")
        .map(|value| value.split(':').next().unwrap_or(value).to_string())
        .unwrap_or_else(|| local_addr.ip().to_string());
    let server_port = raw_headers
        .get("host")
        .and_then(|value| value.split(':').nth(1))
        .and_then(|value| value.parse::<u16>().ok())
        .unwrap_or_else(|| local_addr.port());

    Ok(RequestEnvelope {
        request_id: format!("http-{}", uuid_like()),
        method,
        path_info: normalize_path(&path),
        query_string,
        server_name,
        server_port,
        scheme,
        remote_addr: peer_addr.ip().to_string(),
        headers: raw_headers.clone(),
        body_base64: general_purpose::STANDARD.encode(body),
    })
}

fn split_target(target: &str) -> (String, String) {
    if let Some((path, query)) = target.split_once('?') {
        (path.to_string(), query.to_string())
    } else {
        (target.to_string(), String::new())
    }
}

fn uuid_like() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format!("{:x}{:x}", now.as_secs(), now.subsec_nanos())
}

pub fn response_to_http_bytes(
    response: &ResponseEnvelope,
    connection_close: bool,
) -> Result<Vec<u8>, RuntimeError> {
    let body = response.body_bytes()?;
    let mut bytes = Vec::new();
    let reason = status_reason(response.status);
    write!(
        bytes,
        "HTTP/1.1 {} {}\r\n",
        response.status,
        reason
    )?;

    for (name, value) in &response.headers {
        write!(bytes, "{}: {}\r\n", canonical_header_name(name), value)?;
    }

    if !response
        .headers
        .keys()
        .any(|name| name.eq_ignore_ascii_case("content-length"))
    {
        write!(bytes, "Content-Length: {}\r\n", body.len())?;
    }

    if connection_close {
        write!(bytes, "Connection: close\r\n")?;
    }

    write!(bytes, "\r\n")?;
    bytes.extend_from_slice(&body);
    Ok(bytes)
}

fn canonical_header_name(name: &str) -> String {
    name.split('-')
        .map(|segment| {
            let mut chars = segment.chars();
            match chars.next() {
                Some(first) => {
                    let mut output = first.to_ascii_uppercase().to_string();
                    output.push_str(chars.as_str().to_ascii_lowercase().as_str());
                    output
                }
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join("-")
}

fn status_reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        301 => "Moved Permanently",
        302 => "Found",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        408 => "Request Timeout",
        422 => "Unprocessable Entity",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "OK",
    }
}

#[derive(Debug, Deserialize)]
pub struct ApiGatewayV2Event {
    #[serde(default)]
    pub raw_path: String,
    #[serde(default)]
    pub raw_query_string: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub is_base64_encoded: bool,
    #[serde(default)]
    pub request_context: ApiGatewayV2RequestContext,
}

#[derive(Debug, Deserialize, Default)]
pub struct ApiGatewayV2RequestContext {
    #[serde(default)]
    pub http: ApiGatewayV2Http,
}

#[derive(Debug, Deserialize, Default)]
pub struct ApiGatewayV2Http {
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub source_ip: String,
    #[serde(default)]
    pub protocol: String,
}

pub fn request_from_apigw_v2(
    event: ApiGatewayV2Event,
    request_id: String,
) -> Result<RequestEnvelope, RuntimeError> {
    let body_bytes = match event.body {
        Some(body) if event.is_base64_encoded => general_purpose::STANDARD
            .decode(body.as_bytes())
            .map_err(|err| RuntimeError::protocol(format!("invalid API Gateway body encoding: {err}")))?,
        Some(body) => body.into_bytes(),
        None => Vec::new(),
    };

    let host = event
        .headers
        .get("host")
        .cloned()
        .unwrap_or_else(|| "localhost".to_string());
    let scheme = event
        .headers
        .get("x-forwarded-proto")
        .cloned()
        .unwrap_or_else(|| "https".to_string());

    let (server_name, server_port) = split_host_port(&host, &scheme);

    Ok(RequestEnvelope {
        request_id,
        method: if event.request_context.http.method.is_empty() {
            "GET".to_string()
        } else {
            event.request_context.http.method
        },
        path_info: {
            let raw_path = if event.raw_path.is_empty() {
            &event.request_context.http.path
            } else {
                &event.raw_path
            };
            let path = normalize_path(raw_path);
            if path.is_empty() { "/".to_string() } else { path }
        },
        query_string: event.raw_query_string,
        server_name,
        server_port,
        scheme,
        remote_addr: if event.request_context.http.source_ip.is_empty() {
            "127.0.0.1".to_string()
        } else {
            event.request_context.http.source_ip
        },
        headers: event.headers,
        body_base64: general_purpose::STANDARD.encode(body_bytes),
    })
}

fn split_host_port(host: &str, scheme: &str) -> (String, u16) {
    if let Some((name, port)) = host.rsplit_once(':') {
        if let Ok(port) = port.parse::<u16>() {
            return (name.to_string(), port);
        }
    }

    let port = if scheme.eq_ignore_ascii_case("https") { 443 } else { 80 };
    (host.to_string(), port)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn write_fake_worker() -> PathBuf {
        let script_path = std::env::temp_dir().join(format!("faar-worker-{}.rb", uuid_like()));
        fs::write(
            &script_path,
            r#"
require 'json'
STDOUT.sync = true
STDERR.sync = true
STDIN.each_line do |line|
  request = JSON.parse(line)
  body = ["hello #{request['method']}"].pack('m0')
  STDOUT.puts(JSON.generate({
    status: 200,
    headers: { 'content-type' => 'text/plain; charset=utf-8' },
    body_base64: body
  }))
end
"#,
        )
        .expect("write fake worker");
        script_path
    }

    #[test]
    fn normalizes_percent_encoded_paths() {
        assert_eq!(normalize_path("/posts/%7Bid%7D"), "/posts/{id}");
    }

    #[test]
    fn runtime_executes_worker_request() {
        let worker = write_fake_worker();
        let config = RuntimeConfig {
            ruby_command: PathBuf::from("ruby"),
            bridge_script: worker.clone(),
            config_ru: PathBuf::from("config.ru"),
            timeout: Duration::from_secs(5),
        };
        let runtime = CoreRuntime::new(config).expect("runtime");
        let request = RequestEnvelope {
            request_id: "req-1".to_string(),
            method: "GET".to_string(),
            path_info: "/".to_string(),
            query_string: String::new(),
            server_name: "localhost".to_string(),
            server_port: 3000,
            scheme: "http".to_string(),
            remote_addr: "127.0.0.1".to_string(),
            headers: BTreeMap::new(),
            body_base64: general_purpose::STANDARD.encode(Vec::<u8>::new()),
        };

        let response = runtime.handle(request);
        assert_eq!(response.status, 200);
        assert_eq!(
            String::from_utf8(response.body_bytes().expect("body")).expect("utf8"),
            "hello GET"
        );

        let _ = fs::remove_file(worker);
    }

    #[test]
    fn parses_http_request_envelope() {
        let local_addr = "127.0.0.1:3000".parse().unwrap();
        let peer_addr = "127.0.0.1:45678".parse().unwrap();
        let mut headers = BTreeMap::new();
        headers.insert("host".to_string(), "example.test:3000".to_string());
        headers.insert("x-forwarded-proto".to_string(), "https".to_string());
        let request = parse_http_request(
            "POST /hello%20world?q=1 HTTP/1.1",
            b"body".to_vec(),
            local_addr,
            peer_addr,
            &headers,
        )
        .expect("request");

        assert_eq!(request.method, "POST");
        assert_eq!(request.path_info, "/hello world");
        assert_eq!(request.query_string, "q=1");
        assert_eq!(request.server_name, "example.test");
        assert_eq!(request.server_port, 3000);
        assert_eq!(request.scheme, "https");
        assert_eq!(request.remote_addr, "127.0.0.1");
    }

    #[test]
    fn builds_http_response_bytes() {
        let mut headers = BTreeMap::new();
        headers.insert("content-type".to_string(), "text/plain".to_string());
        let response = ResponseEnvelope {
            status: 200,
            headers,
            body_base64: general_purpose::STANDARD.encode("ok"),
        };

        let bytes = response_to_http_bytes(&response, true).expect("bytes");
        let text = String::from_utf8(bytes).expect("utf8");
        assert!(text.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(text.contains("Content-Type: text/plain\r\n"));
        assert!(text.contains("Content-Length: 2\r\n"));
        assert!(text.ends_with("ok"));
    }
}
