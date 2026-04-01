use faar::{
    request_from_apigw_v2, ApiGatewayV2Event, CoreRuntime, ResponseEnvelope, RuntimeConfig,
};
use serde_json::json;
use std::env;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let runtime_api = env::var("AWS_LAMBDA_RUNTIME_API")?;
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

    loop {
        let (request_id, event) = next_event(&runtime_api)?;
        let request = match request_from_apigw_v2(event, request_id.clone()) {
            Ok(request) => request,
            Err(err) => {
                post_error(&runtime_api, &request_id, &err.to_string())?;
                continue;
            }
        };

        let response = runtime.handle(request);
        post_response(&runtime_api, &request_id, response)?;
    }
}

fn next_event(
    runtime_api: &str,
) -> Result<(String, ApiGatewayV2Event), Box<dyn std::error::Error>> {
    let mut stream = TcpStream::connect(runtime_api)?;
    let request = format!(
        "GET /2018-06-01/runtime/invocation/next HTTP/1.1\r\nHost: {runtime_api}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes())?;

    let mut response = Vec::new();
    stream.read_to_end(&mut response)?;
    let response_text = String::from_utf8_lossy(&response).into_owned();
    let (head, body) = split_http_response(&response_text);
    let request_id = head
        .lines()
        .find_map(|line| {
            line.strip_prefix("Lambda-Runtime-Aws-Request-Id:")
                .map(|value| value.trim().to_string())
        })
        .ok_or("missing Lambda request id")?;
    let event: ApiGatewayV2Event = serde_json::from_str(body)?;
    Ok((request_id, event))
}

fn post_response(
    runtime_api: &str,
    request_id: &str,
    response: ResponseEnvelope,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut stream = TcpStream::connect(runtime_api)?;
    let body = serde_json::to_string(&json!({
        "statusCode": response.status,
        "headers": response.headers,
        "body": response.body_base64,
        "isBase64Encoded": true
    }))?;
    let request = format!(
        "POST /2018-06-01/runtime/invocation/{request_id}/response HTTP/1.1\r\nHost: {runtime_api}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes())?;
    Ok(())
}

fn post_error(
    runtime_api: &str,
    request_id: &str,
    message: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut stream = TcpStream::connect(runtime_api)?;
    let body = serde_json::to_string(&json!({ "errorMessage": message }))?;
    let request = format!(
        "POST /2018-06-01/runtime/invocation/{request_id}/error HTTP/1.1\r\nHost: {runtime_api}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes())?;
    Ok(())
}

fn split_http_response(response: &str) -> (&str, &str) {
    if let Some((head, body)) = response.split_once("\r\n\r\n") {
        (head, body)
    } else {
        (response, "")
    }
}
