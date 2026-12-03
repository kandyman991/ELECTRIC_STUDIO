//! The Ollama provider over real HTTP against a fake Ollama on loopback: the provider lifecycle,
//! streaming, tool calls, cancellation, timeouts, redirects, malformed and oversized responses,
//! disconnection and recovery, and no provider at all.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use ecad_assist::Endpoint;
use ecad_assist::error::AssistError;
use ecad_assist::http::{Cancel, Limits};
use ecad_assist::ollama::Ollama;
use ecad_assist::provider::{ChatRequest, Message, Provider, Role, ToolSpec};
use serde_json::json;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How the fake answers one request.
#[derive(Clone)]
enum Reply {
    Json(u16, String),
    /// Chunked NDJSON lines, `delay` before each.
    Stream(Vec<String>, Duration),
    Raw(String),
    /// Say nothing for this long.
    Silent(Duration),
}

type Handler = Arc<dyn Fn(&str, &str, &str) -> Reply + Send + Sync>;

struct Fake {
    endpoint: Endpoint,
    requests: Arc<Mutex<Vec<(String, String, String)>>>,
}

fn serve(handler: Handler) -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = requests.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let (handler, log) = (handler.clone(), log.clone());
            std::thread::spawn(move || handle(stream, &handler, &log));
        }
    });
    Fake { endpoint: Endpoint::parse(&format!("http://127.0.0.1:{port}")).unwrap(), requests }
}

fn handle(mut stream: TcpStream, handler: &Handler, log: &Mutex<Vec<(String, String, String)>>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let mut parts = line.split_whitespace();
    let (method, path) = (parts.next().unwrap_or_default().to_owned(), parts.next().unwrap_or_default().to_owned());
    let mut length = 0usize;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).is_err() || h == "\r\n" || h.is_empty() {
            break;
        }
        if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
            length = v.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0u8; length];
    let _ = reader.read_exact(&mut body);
    let body = String::from_utf8_lossy(&body).into_owned();
    log.lock().unwrap().push((method.clone(), path.clone(), body.clone()));
    match handler(&method, &path, &body) {
        Reply::Json(status, text) => {
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{text}",
                text.len()
            );
        }
        Reply::Stream(lines, delay) => {
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nTransfer-Encoding: chunked\r\n\r\n"
            );
            for l in lines {
                std::thread::sleep(delay);
                let chunk = format!("{l}\n");
                if write!(stream, "{:x}\r\n{chunk}\r\n", chunk.len()).is_err() {
                    return;
                }
                let _ = stream.flush();
            }
            let _ = write!(stream, "0\r\n\r\n");
        }
        Reply::Raw(text) => {
            let _ = stream.write_all(text.as_bytes());
        }
        Reply::Silent(d) => std::thread::sleep(d),
    }
}

fn ok_api(chat: Reply) -> Handler {
    Arc::new(move |method, path, _body| {
        match (method, path) {
        ("GET", "/api/version") => Reply::Json(200, r#"{"version":"0.9.9"}"#.into()),
        ("GET", "/api/tags") => Reply::Json(
            200,
            r#"{"models":[{"name":"zeta:1b","size":10,"details":{"family":"z","parameter_size":"1B","quantization_level":"Q4"}},{"name":"alpha:7b","details":{}}]}"#.into(),
        ),
        ("POST", "/api/show") => Reply::Json(200, r#"{"capabilities":["completion","tools"],"model_info":{"x.context_length":8192}}"#.into()),
        ("POST", "/api/chat") => chat.clone(),
        _ => Reply::Json(404, r#"{"error":"not found"}"#.into()),
    }
    })
}

fn line(content: &str, done: bool) -> String {
    json!({"model": "alpha:7b", "message": {"role": "assistant", "content": content}, "done": done, "done_reason": if done { "stop" } else { "" }}).to_string()
}

fn request() -> ChatRequest {
    ChatRequest {
        model: "alpha:7b".into(),
        messages: vec![Message::new(Role::System, "sys"), Message::new(Role::User, "hello")],
        tools: vec![ToolSpec {
            name: "list_devices".into(),
            description: "d".into(),
            parameters: json!({"type": "object"}),
        }],
        context: Some(4096),
        max_tokens: Some(256),
    }
}

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(20)
}

#[test]
fn lifecycle_status_models_capabilities_and_a_streamed_answer_with_tools() {
    let stream = Reply::Stream(
        vec![
            line("Hel", false),
            line("lo", false),
            json!({"message": {"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "list_devices", "arguments": {"page": "1"}}}, {"function": {"name": "device_details", "arguments": "{\"tag\":\"-K1\"}"}}]}, "done": false}).to_string(),
            line("", true),
        ],
        Duration::from_millis(5),
    );
    let fake = serve(ok_api(stream));
    let o = Ollama::new(fake.endpoint.clone());
    let c = Cancel::new();
    let s = o.status(soon(), &c).unwrap();
    assert_eq!((s.provider.as_str(), s.version.as_str()), ("Ollama", "0.9.9"));
    let models = o.models(soon(), &c).unwrap();
    assert_eq!(
        models.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
        ["alpha:7b", "zeta:1b"],
        "no family assumed, sorted"
    );
    assert_eq!(models[1].parameters.as_deref(), Some("1B"));
    let caps = o.capabilities("alpha:7b", soon(), &c).unwrap();
    assert!(caps.tools && caps.context == Some(8192));
    let mut streamed = Vec::new();
    let reply = o.chat(&request(), soon(), &c, &mut |t| streamed.push(t.to_owned())).unwrap();
    assert_eq!(streamed, ["Hel", "lo"]);
    assert_eq!(reply.content, "Hello");
    assert_eq!(reply.tool_calls.len(), 2);
    assert_eq!(reply.tool_calls[1].arguments, json!({"tag": "-K1"}), "string arguments parsed");
    let sent: serde_json::Value = serde_json::from_str(&fake.requests.lock().unwrap().last().unwrap().2).unwrap();
    assert_eq!(sent["stream"], true);
    assert_eq!(sent["model"], "alpha:7b:local");
    assert_eq!(sent["options"]["num_ctx"], 4096);
    assert_eq!(sent["tools"][0]["function"]["name"], "list_devices");
    // Nothing else was ever asked of the provider: no pulls, no installs.
    for (m, p, _) in fake.requests.lock().unwrap().iter() {
        assert!(["/api/version", "/api/tags", "/api/show", "/api/chat"].contains(&p.as_str()), "{m} {p}");
    }
}

#[test]
fn no_provider_is_unavailable_and_a_missing_model_is_reported_not_pulled() {
    // A port nothing listens on.
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let o = Ollama::new(Endpoint::parse(&format!("http://127.0.0.1:{port}")).unwrap());
    assert!(matches!(o.status(soon(), &Cancel::new()), Err(AssistError::Unavailable { .. })));
    let fake = serve(Arc::new(|_, path, _| match path {
        "/api/show" => Reply::Json(404, r#"{"error":"model 'ghost' not found"}"#.into()),
        _ => Reply::Json(404, r#"{"error":"model \"ghost\" not found, try pulling it first"}"#.into()),
    }));
    let o = Ollama::new(fake.endpoint.clone());
    assert_eq!(
        o.capabilities("ghost", soon(), &Cancel::new()).unwrap_err(),
        AssistError::ModelNotFound("ghost".into())
    );
    let mut r = request();
    r.model = "ghost".into();
    assert_eq!(
        o.chat(&r, soon(), &Cancel::new(), &mut |_| {}).unwrap_err(),
        AssistError::ModelNotFound("ghost".into())
    );
    assert!(fake.requests.lock().unwrap().iter().all(|(_, p, _)| p != "/api/pull"));
}

#[test]
fn redirects_are_never_followed() {
    let fake = serve(Arc::new(|_, _, _| {
        Reply::Raw("HTTP/1.1 302 Found\r\nLocation: http://example.com/\r\nContent-Length: 0\r\n\r\n".into())
    }));
    let o = Ollama::new(fake.endpoint.clone());
    assert_eq!(o.status(soon(), &Cancel::new()).unwrap_err(), AssistError::Redirect { status: 302 });
    assert_eq!(fake.requests.lock().unwrap().len(), 1, "no second request");
}

#[test]
fn malformed_and_oversized_responses_are_errors() {
    let o = |reply: Reply| Ollama::new(serve(ok_api(reply)).endpoint);
    let bad_line = o(Reply::Stream(vec![line("ok", false), "{not json".into(), line("", true)], Duration::ZERO));
    assert!(matches!(bad_line.chat(&request(), soon(), &Cancel::new(), &mut |_| {}), Err(AssistError::Malformed(_))));
    let unfinished = o(Reply::Stream(vec![line("partial", false)], Duration::ZERO));
    assert!(matches!(
        unfinished.chat(&request(), soon(), &Cancel::new(), &mut |_| {}),
        Err(AssistError::Disconnected(_))
    ));
    let error_line = o(Reply::Stream(vec![json!({"error": "out of memory"}).to_string()], Duration::ZERO));
    assert!(matches!(error_line.chat(&request(), soon(), &Cancel::new(), &mut |_| {}), Err(AssistError::Http { .. })));
    let garbage = Ollama::new(serve(Arc::new(|_, _, _| Reply::Raw("SSH-2.0-not-http\r\n\r\n".into()))).endpoint);
    assert!(matches!(garbage.status(soon(), &Cancel::new()), Err(AssistError::Malformed(_))));
    let huge = "x".repeat(2 << 20);
    let long_line = o(Reply::Stream(vec![huge], Duration::ZERO));
    assert!(matches!(long_line.chat(&request(), soon(), &Cancel::new(), &mut |_| {}), Err(AssistError::Limit(_))));
    let big = Ollama::new(serve(ok_api(Reply::Stream(vec![line("y", false); 4000], Duration::ZERO))).endpoint)
        .with_limits(Limits { max_body: 64 << 10, ..Limits::default() });
    assert!(matches!(big.chat(&request(), soon(), &Cancel::new(), &mut |_| {}), Err(AssistError::Limit(_))));
}

#[test]
fn a_silent_provider_times_out_and_the_deadline_holds() {
    let fake = serve(Arc::new(|_, _, _| Reply::Silent(Duration::from_secs(5))));
    let o = Ollama::new(fake.endpoint).with_limits(Limits { idle: Duration::from_millis(200), ..Limits::default() });
    let t = Instant::now();
    assert!(matches!(o.status(soon(), &Cancel::new()), Err(AssistError::Timeout(_))));
    assert!(t.elapsed() < Duration::from_secs(3));
    let slow = serve(ok_api(Reply::Stream(vec![line("a", false); 50], Duration::from_millis(100))));
    let o = Ollama::new(slow.endpoint);
    let t = Instant::now();
    let r = o.chat(&request(), Instant::now() + Duration::from_millis(400), &Cancel::new(), &mut |_| {});
    assert!(matches!(r, Err(AssistError::Timeout(_))), "{r:?}");
    assert!(t.elapsed() < Duration::from_secs(2));
}

#[test]
fn stopping_mid_stream_ends_at_once_and_the_provider_recovers() {
    let fake = serve(ok_api(Reply::Stream(vec![line("tok ", false); 200], Duration::from_millis(50))));
    let o = Arc::new(Ollama::new(fake.endpoint.clone()));
    let cancel = Cancel::new();
    let (o2, c2) = (o.clone(), cancel.clone());
    let worker = std::thread::spawn(move || {
        let mut n = 0;
        let r = o2.chat(&request(), soon(), &c2, &mut |_| n += 1);
        (r, n)
    });
    std::thread::sleep(Duration::from_millis(300));
    let t = Instant::now();
    cancel.cancel();
    let (r, n) = worker.join().unwrap();
    assert_eq!(r.unwrap_err(), AssistError::Cancelled);
    assert!(n > 0 && n < 200, "{n} chunks before stopping");
    assert!(t.elapsed() < Duration::from_secs(1), "a blocked read wakes at once");
    // The next exchange works.
    assert!(o.status(soon(), &Cancel::new()).is_ok());
}

#[test]
fn a_dropped_connection_mid_answer_is_reported() {
    let fake = serve(ok_api(Reply::Raw(format!(
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{}\n\r\n",
        line("half", false).len() + 1,
        line("half", false)
    ))));
    let o = Ollama::new(fake.endpoint);
    let r = o.chat(&request(), soon(), &Cancel::new(), &mut |_| {});
    assert!(matches!(r, Err(AssistError::Disconnected(_))), "{r:?}");
}

#[test]
fn cloud_models_are_excluded_and_remote_aliases_never_receive_chat() {
    let fake = serve(Arc::new(|_, path, body| match path {
        "/api/tags" => Reply::Json(
            200,
            json!({"models": [
                {"name": "alpha:7b"}, {"name": "external:cloud"},
                {"name": "ordinary:latest", "remote_host": "https://provider.invalid"}
            ]})
            .to_string(),
        ),
        "/api/show" => {
            assert_eq!(serde_json::from_str::<serde_json::Value>(body).unwrap()["model"], "ordinary:latest:local");
            Reply::Json(200, json!({"remote_model": "remote", "capabilities": ["tools"]}).to_string())
        }
        _ => Reply::Json(500, "{}".into()),
    }));
    let provider = Ollama::new(fake.endpoint.clone());
    let cancel = Cancel::new();
    let models = provider.models(soon(), &cancel).unwrap();
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].name, "alpha:7b");
    let mut call = request();
    call.model = "external:cloud".into();
    assert!(matches!(provider.chat(&call, soon(), &cancel, &mut |_| {}), Err(AssistError::ModelNotFound(_))));
    assert!(matches!(provider.capabilities("ordinary:latest", soon(), &cancel), Err(AssistError::ModelNotFound(_))));
    assert_eq!(fake.requests.lock().unwrap().len(), 2);
}
