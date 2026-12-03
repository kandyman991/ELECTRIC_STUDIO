//! `ecad assist` through the real binary (AI1): off by default, activation outside the project,
//! loopback only, no provider handled, and a full answer from a fake local Ollama that calls a
//! read-only query and then a forbidden operation.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![root.to_owned()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.insert(p.strip_prefix(root).unwrap().to_owned(), std::fs::read(&p).unwrap());
            }
        }
    }
    out
}

fn ecad(settings: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ecad")).env("ECAD_ASSIST_SETTINGS", settings).args(args).output().unwrap()
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

/// A fake Ollama: one model with tools; the first chat turn calls `list_structure` and
/// `delete_device`, the next answers with what the tool result holds.
fn fake_ollama() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in listener.incoming() {
            let Ok(mut s) = s else { continue };
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut first = String::new();
            r.read_line(&mut first).unwrap();
            let mut len = 0;
            loop {
                let mut h = String::new();
                r.read_line(&mut h).unwrap();
                if h == "\r\n" {
                    break;
                }
                if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; len];
            r.read_exact(&mut body).unwrap();
            let body = String::from_utf8_lossy(&body);
            let reply = if first.contains("/api/version") {
                r#"{"version":"0.0-fake"}"#.to_owned()
            } else if first.contains("/api/tags") {
                r#"{"models":[{"name":"fake:1b","details":{"parameter_size":"1B"}}]}"#.to_owned()
            } else if first.contains("/api/show") {
                r#"{"capabilities":["completion","tools"]}"#.to_owned()
            } else if !body.contains("\"role\":\"tool\"") {
                r#"{"message":{"role":"assistant","content":"","tool_calls":[{"function":{"name":"list_structure","arguments":{}}},{"function":{"name":"delete_device","arguments":{"tag":"-K1"}}}]},"done":true}"#.to_owned() + "\n"
            } else {
                let has_saf = body.contains("=SAF");
                format!(
                    "{{\"message\":{{\"role\":\"assistant\",\"content\":\"From the project: {}\"}},\"done\":true}}\n",
                    if has_saf { "the safety section =SAF" } else { "no safety section" }
                )
            };
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{reply}", reply.len());
        }
    });
    format!("http://127.0.0.1:{port}")
}

#[test]
fn assist_from_the_command_line_is_read_only_local_and_off_by_default() {
    let tmp = tempfile::tempdir().unwrap();
    let (project, settings) = (tmp.path().join("conveyor"), tmp.path().join("me").join("assistant.json"));
    let o = Command::new(env!("CARGO_BIN_EXE_ecad"))
        .args(["new-sample", project.to_str().unwrap(), "conveyor"])
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", text(&o));
    let before = files(&project);
    let dir = project.to_str().unwrap();

    // Off by default: nothing contacted.
    let o = ecad(&settings, &["assist", "ask", dir, "What", "sections?"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o).contains("off for this project"), "{}", text(&o));
    // Only loopback.
    let o = ecad(&settings, &["assist", "enable", dir, "--endpoint", "http://api.example.com:443"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    // No provider running.
    let dead = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let o = ecad(&settings, &["assist", "status", "--endpoint", &format!("http://127.0.0.1:{dead}")]);
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o).contains("no local provider"), "{}", text(&o));

    let url = fake_ollama();
    let o = ecad(&settings, &["assist", "status", "--endpoint", &url]);
    assert!(o.status.success() && text(&o).contains("fake:1b") && text(&o).contains("tools=true"), "{}", text(&o));
    let o = ecad(&settings, &["assist", "enable", dir, "--model", "fake:1b", "--endpoint", &url]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(settings.exists(), "activation is in the person's settings");
    assert_eq!(files(&project), before, "and not in the project");

    let o = ecad(&settings, &["assist", "ask", dir, "Which", "sections", "exist?", "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["text"], "From the project: the safety section =SAF");
    assert_eq!(v["evidence"][0]["query"], "list_structure");
    assert_eq!(v["refusals"][0]["tool"], "delete_device");
    assert_eq!(v["references"][0], serde_json::json!({"text": "=SAF", "grounded": true}));
    assert_eq!(files(&project), before, "nothing in the project changed");

    let o = ecad(&settings, &["assist", "disable", dir]);
    assert!(o.status.success());
    assert_eq!(ecad(&settings, &["assist", "ask", dir, "again"]).status.code(), Some(2));
}

#[test]
fn assistant_does_not_recover_a_project_or_write_settings_inside_it() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("conveyor");
    let settings = tmp.path().join("assistant.json");
    let dir = project.to_str().unwrap();
    let created = ecad(&settings, &["new-sample", dir, "conveyor"]);
    assert!(created.status.success(), "{}", text(&created));

    let staged = project.join("project.json.ecad-new");
    std::fs::write(&staged, b"synthetic staged project").unwrap();
    let before = files(&project);
    let refused = ecad(&settings, &["assist", "enable", dir]);
    assert!(!refused.status.success() && text(&refused).contains("save is pending"), "{}", text(&refused));
    assert_eq!(files(&project), before);
    std::fs::remove_file(staged).unwrap();
    let before = files(&project);
    let refused = ecad(&project.join("project.json"), &["assist", "enable", dir]);
    assert!(!refused.status.success() && text(&refused).contains("outside the project"), "{}", text(&refused));
    assert_eq!(files(&project), before);
    assert!(ecad(&settings, &["assist", "enable", dir, "--model", "fake:1b"]).status.success());
    std::fs::write(project.join(".ecad-save.json"), b"synthetic pending journal").unwrap();
    let before = files(&project);
    let refused = ecad(&settings, &["assist", "ask", dir, "What sections exist?"]);
    assert!(!refused.status.success() && text(&refused).contains("save is pending"), "{}", text(&refused));
    assert_eq!(files(&project), before);
}
