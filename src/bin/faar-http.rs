use faar::{
    error_response, parse_http_request, read_http_request, response_to_http_bytes, CoreRuntime,
    RuntimeConfig,
};
use std::env;
use std::io::Write;
use std::net::TcpListener;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let listen = env::var("FAAR_HTTP_BIND").unwrap_or_else(|_| "127.0.0.1:3000".to_string());
    let config_ru = env::var("FAAR_CONFIG_RU").unwrap_or_else(|_| "config.ru".to_string());
    let ruby_command = env::var("FAAR_RUBY").unwrap_or_else(|_| "ruby".to_string());
    let bridge_script = env::var("FAAR_BRIDGE_SCRIPT")
        .unwrap_or_else(|_| "lib/faar/bridge_worker.rb".to_string());

    let config = RuntimeConfig {
        ruby_command: PathBuf::from(ruby_command),
        bridge_script: PathBuf::from(bridge_script),
        config_ru: PathBuf::from(config_ru),
        timeout: std::time::Duration::from_secs(
            env::var("FAAR_TIMEOUT_SECS")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(5),
        ),
    };

    let runtime = CoreRuntime::new(config)?;
    let listener = TcpListener::bind(&listen)?;
    eprintln!("faar-http listening on {listen}");

    for connection in listener.incoming() {
        let mut stream = match connection {
            Ok(stream) => stream,
            Err(err) => {
                eprintln!("accept error: {err}");
                continue;
            }
        };

        let local_addr = stream.local_addr()?;
        let peer_addr = stream.peer_addr()?;
        let (request_line, headers, body) = match read_http_request(&mut stream) {
            Ok(value) => value,
            Err(err) => {
                let response = error_response(400, err.to_string());
                let bytes = response_to_http_bytes(&response, true)?;
                stream.write_all(&bytes)?;
                continue;
            }
        };

        let request = match parse_http_request(&request_line, body, local_addr, peer_addr, &headers) {
            Ok(request) => request,
            Err(err) => {
                let response = error_response(400, err.to_string());
                let bytes = response_to_http_bytes(&response, true)?;
                stream.write_all(&bytes)?;
                continue;
            }
        };

        let response = runtime.handle(request);
        let bytes = response_to_http_bytes(&response, true)?;
        stream.write_all(&bytes)?;
    }

    Ok(())
}
