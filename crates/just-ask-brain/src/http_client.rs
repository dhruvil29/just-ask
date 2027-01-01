//! Zero-dependency HTTP/1.1 Client for local Ollama / llama.cpp / vLLM / Sherpa-ONNX
//! loopback servers (direct `std::net::TcpStream`) plus HTTPS transport via system `curl`
//! for optional free-tier/BYOK cloud providers (Gemini, Groq, OpenRouter, OpenAI).

use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::Command;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

#[derive(Debug, Clone)]
pub struct HttpError {
    pub message: String,
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HTTP error: {}", self.message)
    }
}

impl std::error::Error for HttpError {}

/// Security guard: ensures local-only endpoints strictly resolve to loopback (`127.0.0.1` or `localhost`).
pub fn is_loopback_url(url: &str) -> bool {
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
        .unwrap_or("");
    let host_port = rest.split('/').next().unwrap_or("");
    let host = host_port.split(':').next().unwrap_or("");
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

/// Performs an HTTP(S) POST with JSON body and optional Bearer authorization header.
/// Uses pure-Rust `TcpStream` for plain `http://` (zero subprocess overhead for local LLMs/ASR)
/// and delegates TLS `https://` to system `curl` without ever exposing secrets in argv.
pub fn post_json(
    url: &str,
    json_body: &str,
    bearer_token: Option<&str>,
    timeout_secs: u64,
    loopback_only: bool,
) -> Result<HttpResponse, HttpError> {
    if loopback_only && !is_loopback_url(url) {
        return Err(HttpError {
            message: format!("refused non-loopback URL in local-only mode: '{url}'"),
        });
    }

    if let Some(rest) = url.strip_prefix("http://") {
        post_http_tcp(rest, json_body, bearer_token, timeout_secs)
    } else if url.starts_with("https://") {
        post_https_curl(url, json_body, bearer_token, timeout_secs)
    } else {
        Err(HttpError {
            message: format!("unsupported URL scheme in '{url}'"),
        })
    }
}

fn post_http_tcp(
    host_and_path: &str,
    json_body: &str,
    bearer_token: Option<&str>,
    timeout_secs: u64,
) -> Result<HttpResponse, HttpError> {
    let (host_port, path) = match host_and_path.find('/') {
        Some(idx) => (&host_and_path[..idx], &host_and_path[idx..]),
        None => (host_and_path, "/"),
    };
    let addr = if host_port.contains(':') {
        host_port.to_string()
    } else {
        format!("{host_port}:80")
    };

    let mut stream = TcpStream::connect(&addr).map_err(|e| HttpError {
        message: format!("connect to {addr} failed: {e}"),
    })?;
    let timeout = Duration::from_secs(timeout_secs.max(1));
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));

    let mut req = format!(
        "POST {path} HTTP/1.1\r\n\
         Host: {host_port}\r\n\
         Content-Type: application/json\r\n\
         Content-Length: {}\r\n\
         Connection: close\r\n",
        json_body.len()
    );
    if let Some(tok) = bearer_token {
        if !tok.is_empty() {
            req.push_str(&format!("Authorization: Bearer {tok}\r\n"));
        }
    }
    req.push_str("\r\n");
    req.push_str(json_body);

    stream.write_all(req.as_bytes()).map_err(|e| HttpError {
        message: format!("write failed: {e}"),
    })?;

    let mut raw = String::new();
    stream.read_to_string(&mut raw).map_err(|e| HttpError {
        message: format!("read failed: {e}"),
    })?;

    parse_http_response(&raw)
}

fn parse_http_response(raw: &str) -> Result<HttpResponse, HttpError> {
    let (head, body_raw) = raw
        .split_once("\r\n\r\n")
        .or_else(|| raw.split_once("\n\n"))
        .ok_or_else(|| HttpError {
            message: "malformed HTTP response (missing header separator)".into(),
        })?;

    let status_line = head.lines().next().unwrap_or("");
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| HttpError {
            message: format!("invalid HTTP status line: '{status_line}'"),
        })?;

    let is_chunked = head
        .lines()
        .any(|l| l.to_ascii_lowercase().contains("transfer-encoding: chunked"));

    let body = if is_chunked {
        decode_chunked(body_raw)
    } else {
        body_raw.to_string()
    };

    Ok(HttpResponse { status, body })
}

fn decode_chunked(input: &str) -> String {
    let mut out = String::new();
    let mut rest = input;
    loop {
        let Some((len_line, after_len)) = rest.split_once("\r\n") else {
            break;
        };
        let hex_str = len_line.split(';').next().unwrap_or("").trim();
        let Ok(len) = usize::from_str_radix(hex_str, 16) else {
            break;
        };
        if len == 0 || len > after_len.len() {
            break;
        }
        out.push_str(&after_len[..len]);
        rest = after_len[len..].strip_prefix("\r\n").unwrap_or(&after_len[len..]);
    }
    out
}

fn post_https_curl(
    url: &str,
    json_body: &str,
    bearer_token: Option<&str>,
    timeout_secs: u64,
) -> Result<HttpResponse, HttpError> {
    let mut cmd = Command::new("curl");
    cmd.arg("-sS")
        .arg("--max-time")
        .arg(timeout_secs.to_string())
        .arg("-X")
        .arg("POST")
        .arg("-H")
        .arg("Content-Type: application/json")
        .arg("-w")
        .arg("\n%{http_code}")
        .arg("--data-binary")
        .arg("@-");

    // Pass Authorization header via curl `-K -` or stdin config to avoid leaking secrets in process argv
    // When bearer_token is present, write a temporary 0600 curl config in /tmp and remove immediately.
    let mut tmp_hdr: Option<std::path::PathBuf> = None;
    if let Some(tok) = bearer_token {
        if !tok.is_empty() {
            let pid = std::process::id();
            let p = std::env::temp_dir().join(format!("just-ask-hdr-{pid}.cfg"));
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                if let Ok(mut fh) = std::fs::OpenOptions::new()
                    .create(true)
                    .write(true)
                    .truncate(true)
                    .mode(0o600)
                    .open(&p)
                {
                    let _ = writeln!(fh, "header = \"Authorization: Bearer {tok}\"");
                    cmd.arg("-K").arg(&p);
                    tmp_hdr = Some(p);
                }
            }
            #[cfg(not(unix))]
            {
                if std::fs::write(&p, format!("header = \"Authorization: Bearer {tok}\"\n")).is_ok() {
                    cmd.arg("-K").arg(&p);
                    tmp_hdr = Some(p);
                }
            }
        }
    }

    cmd.arg(url)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());

    let mut child = cmd.spawn().map_err(|e| HttpError {
        message: format!("failed to launch curl for HTTPS: {e}"),
    })?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(json_body.as_bytes());
    }
    let output = child.wait_with_output().map_err(|e| HttpError {
        message: format!("curl wait failed: {e}"),
    })?;
    if let Some(p) = tmp_hdr {
        let _ = std::fs::remove_file(p);
    }

    if !output.status.success() {
        let err_txt = String::from_utf8_lossy(&output.stderr);
        return Err(HttpError {
            message: format!("HTTPS request failed: {}", err_txt.trim()),
        });
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let (body, code_str) = stdout.rsplit_once('\n').unwrap_or((&stdout, "200"));
    let status = code_str.trim().parse::<u16>().unwrap_or(200);
    Ok(HttpResponse {
        status,
        body: body.to_string(),
    })
}
