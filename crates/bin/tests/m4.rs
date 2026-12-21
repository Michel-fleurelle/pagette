//! Tests M4 : client MCP stdio réel (JSON-RPC sur les pipes du binaire),
//! requêtes HTTP réelles contre `pagette serve`, et égalité stricte des
//! diagnostics CLI / MCP / API sur le corpus (spec §16 critère 5).
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use serde_json::{json, Value};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_pagette")
}

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn load_json(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn cli(args: &[&str]) -> (i32, Value) {
    let output = Command::new(bin()).args(args).output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    (
        output.status.code().unwrap_or(-1),
        serde_json::from_str(&stdout).unwrap_or_else(|_| panic!("CLI non JSON : {stdout}")),
    )
}

/// Diagnostics + score + pages : le cœur qui doit être identique partout.
fn core(payload: &Value) -> Value {
    json!({
        "diagnostics": payload["diagnostics"],
        "score": payload["score"],
        "pages": payload["pages"],
    })
}

// ---------------------------------------------------------------- client MCP

struct McpClient {
    child: Child,
    stdin: std::process::ChildStdin,
    stdout: BufReader<std::process::ChildStdout>,
    next_id: u64,
}

impl McpClient {
    fn start(root: &Path) -> McpClient {
        let mut child = Command::new(bin())
            .args(["mcp", "--root", root.to_str().unwrap()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let mut client = McpClient {
            child,
            stdin,
            stdout,
            next_id: 0,
        };
        let init = client.request(
            "initialize",
            json!({
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": {"name": "pagette-test", "version": "0"}
            }),
        );
        assert_eq!(init["serverInfo"]["name"], "pagette", "{init}");
        client.notify("notifications/initialized");
        client
    }

    fn send(&mut self, message: &Value) {
        writeln!(self.stdin, "{message}").unwrap();
        self.stdin.flush().unwrap();
    }

    fn notify(&mut self, method: &str) {
        self.send(&json!({"jsonrpc": "2.0", "method": method}));
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let mut line = String::new();
            let read = self.stdout.read_line(&mut line).unwrap();
            assert!(read > 0, "serveur MCP fermé en attendant {method}");
            let message: Value = serde_json::from_str(&line)
                .unwrap_or_else(|_| panic!("ligne MCP non JSON : {line}"));
            if message["id"] == id {
                assert!(
                    message.get("error").is_none(),
                    "{method} erreur protocole : {message}"
                );
                return message["result"].clone();
            }
            // notification du serveur : ignorée
        }
    }

    fn call_tool(&mut self, name: &str, arguments: Value) -> Value {
        self.request("tools/call", json!({"name": name, "arguments": arguments}))
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// ---------------------------------------------------------------- serveur API

struct ApiServer {
    child: Child,
    addr: String,
}

impl ApiServer {
    fn start(root: &Path, token: Option<&str>, extra: &[&str]) -> ApiServer {
        let mut command = Command::new(bin());
        command
            .args(["serve", "--host", "127.0.0.1", "--port", "0", "--root"])
            .arg(root)
            .args(extra)
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        match token {
            Some(token) => {
                command.env("PAGETTE_API_TOKEN", token);
            }
            None => {
                command.env_remove("PAGETTE_API_TOKEN");
            }
        }
        let mut child = command.spawn().unwrap();
        let stderr = child.stderr.take().unwrap();
        let mut reader = BufReader::new(stderr);
        let addr = loop {
            let mut line = String::new();
            let read = reader.read_line(&mut line).unwrap();
            assert!(read > 0, "serveur API fermé au démarrage");
            if let Some(pos) = line.find("http://") {
                let rest = &line[pos + 7..];
                break rest.split_whitespace().next().unwrap().to_string();
            }
        };
        // Drain stderr en arrière-plan pour ne pas bloquer le serveur.
        std::thread::spawn(move || {
            let mut sink = String::new();
            let _ = reader.read_to_string(&mut sink);
        });
        ApiServer { child, addr }
    }

    fn request(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<&Value>,
    ) -> (u16, Value) {
        let body_text = body.map(|b| b.to_string()).unwrap_or_default();
        self.raw(method, path, token, &body_text)
    }

    fn raw(&self, method: &str, path: &str, token: Option<&str>, body: &str) -> (u16, Value) {
        let mut stream = TcpStream::connect(&self.addr).unwrap();
        let auth = token
            .map(|token| format!("Authorization: Bearer {token}\r\n"))
            .unwrap_or_default();
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            self.addr,
            body.len()
        );
        stream.write_all(request.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let (head, body) = response.split_once("\r\n\r\n").expect("réponse HTTP");
        let status: u16 = head
            .split_whitespace()
            .nth(1)
            .and_then(|code| code.parse().ok())
            .expect("statut HTTP");
        let body = if head
            .to_ascii_lowercase()
            .contains("transfer-encoding: chunked")
        {
            decode_chunked(body)
        } else {
            body.to_string()
        };
        let value: Value = serde_json::from_str(&body)
            .unwrap_or_else(|_| panic!("réponse non JSON ({status}) : {body}"));
        (status, value)
    }
}

impl Drop for ApiServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn decode_chunked(body: &str) -> String {
    let mut out = String::new();
    let mut rest = body;
    loop {
        let (size_line, after) = rest.split_once("\r\n").unwrap_or((rest, ""));
        let size = usize::from_str_radix(size_line.trim(), 16).unwrap_or(0);
        if size == 0 {
            break;
        }
        out.push_str(&after[..size.min(after.len())]);
        rest = &after[size.min(after.len())..];
        rest = rest.strip_prefix("\r\n").unwrap_or(rest);
    }
    out
}

// ---------------------------------------------------------------- tests

#[test]
fn mcp_outils_ressources_et_boucle() {
    let examples = workspace().join("examples");
    let mut mcp = McpClient::start(&examples);

    let tools = mcp.request("tools/list", json!({}));
    let names: Vec<&str> = tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    for expected in [
        "document_create",
        "document_validate",
        "document_audit",
        "document_fix",
        "document_apply_patch",
        "document_export",
        "document_preview",
        "document_inspect",
        "pagette_schema",
        "pagette_diagnostics",
        "pagette_doctor",
    ] {
        assert!(
            names.contains(&expected),
            "outil {expected} absent : {names:?}"
        );
    }
    // Schéma d'entrée dérivé de la source unique.
    let audit_tool = tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "document_audit")
        .unwrap();
    assert_eq!(
        audit_tool["inputSchema"]["properties"]["document"]["$id"],
        "pagette/0.1"
    );

    let resources = mcp.request("resources/list", json!({}));
    let uris: Vec<&str> = resources["resources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["uri"].as_str().unwrap())
        .collect();
    assert!(uris.contains(&"pagette://schema"), "{uris:?}");
    assert!(uris.contains(&"pagette://diagnostics"), "{uris:?}");
    let schema = mcp.request("resources/read", json!({"uri": "pagette://schema"}));
    let schema_text = schema["contents"][0]["text"].as_str().unwrap();
    assert!(schema_text.contains("pagette/0.1"));

    // Audit par chemin confiné : le contrat de parité.
    let result = mcp.call_tool("document_audit", json!({"path": "rapport-defectueux.json"}));
    assert_eq!(result["isError"], true, "diagnostics bloquants : {result}");
    let payload = &result["structuredContent"];
    assert_eq!(payload["score"], 75);
    assert_eq!(payload["diagnostics"][0]["measure"]["overflow_mm"], 26.1);

    // Confinement : sortie d'espace refusée.
    let result = mcp.call_tool("document_audit", json!({"path": "../SPEC-MVP.md"}));
    assert_eq!(result["isError"], true);
    assert!(result["structuredContent"]["error"]
        .as_str()
        .unwrap()
        .contains("hors espace"));

    // Création inline puis audit propre.
    let result = mcp.call_tool(
        "document_create",
        json!({"theme": "rapport", "title": "Test MCP", "id": "test-mcp"}),
    );
    assert_eq!(result["isError"], false, "{result}");
    let created = result["structuredContent"]["document"].clone();
    let result = mcp.call_tool("document_audit", json!({"document": created}));
    assert_eq!(result["structuredContent"]["score"], 100, "{result}");

    // Export bloqué puis, après fix, export réel dans l'espace.
    let defective = load_json(&examples.join("rapport-defectueux.json"));
    let result = mcp.call_tool(
        "document_export",
        json!({"document": defective, "out": "dist-m4-test"}),
    );
    assert_eq!(result["isError"], true);
    assert_eq!(result["structuredContent"]["blocked"], true);
    let result = mcp.call_tool(
        "document_fix",
        json!({"document": defective, "dry_run": true}),
    );
    assert_eq!(result["structuredContent"]["after"]["score"], 100);
    let corrected = result["structuredContent"]["document"].clone();
    let result = mcp.call_tool(
        "document_export",
        json!({"document": corrected, "out": "dist-m4-test"}),
    );
    assert_eq!(result["isError"], false, "{result}");
    let out_dir = examples.join("dist-m4-test");
    assert!(out_dir.join("rapport-ventes-2026.pdf").exists());
    assert!(out_dir.join("rapport-ventes-2026.docx").exists());
    let _ = std::fs::remove_dir_all(&out_dir);
}

#[test]
fn egalite_diagnostics_cli_mcp_api() {
    let examples = workspace().join("examples");
    let defective_path = examples.join("rapport-defectueux.json");
    let defective = load_json(&defective_path);
    let complet = load_json(&examples.join("exemple-complet.json"));

    // Référence CLI.
    let (code, cli_audit) = cli(&["audit", defective_path.to_str().unwrap()]);
    assert_eq!(code, 2);
    let (code, cli_complet) = cli(&[
        "audit",
        examples.join("exemple-complet.json").to_str().unwrap(),
    ]);
    assert_eq!(code, 0);

    // MCP inline.
    let mut mcp = McpClient::start(&examples);
    let mcp_audit = mcp.call_tool("document_audit", json!({"document": defective}));
    assert_eq!(core(&mcp_audit["structuredContent"]), core(&cli_audit));
    let mcp_complet = mcp.call_tool("document_audit", json!({"document": complet}));
    assert_eq!(core(&mcp_complet["structuredContent"]), core(&cli_complet));
    assert_eq!(mcp_complet["structuredContent"]["score"], 100);

    // API inline, avec jeton.
    let api = ApiServer::start(&examples, Some("jeton-test"), &[]);
    let (status, api_audit) = api.request(
        "POST",
        "/v1/audit",
        Some("jeton-test"),
        Some(&json!({"document": defective})),
    );
    assert_eq!(status, 422, "diagnostics bloquants : {api_audit}");
    assert_eq!(core(&api_audit), core(&cli_audit));
    let (status, api_complet) = api.request(
        "POST",
        "/v1/audit",
        Some("jeton-test"),
        Some(&json!({"document": complet})),
    );
    assert_eq!(status, 200);
    assert_eq!(core(&api_complet), core(&cli_complet));

    // Fix identique sur les trois interfaces (corpus combiné, racine fixtures).
    let fixtures = workspace().join("tests/fixtures/diagnostics");
    let corpus_path = fixtures.join("corpus-corrigeable.json");
    let corpus = load_json(&corpus_path);
    let (code, cli_fix) = cli(&["fix", corpus_path.to_str().unwrap(), "--safe", "--dry-run"]);
    assert_eq!(code, 0, "{cli_fix}");
    let mut mcp_fixtures = McpClient::start(&fixtures);
    let mcp_fix =
        mcp_fixtures.call_tool("document_fix", json!({"document": corpus, "dry_run": true}));
    let api_fixtures = ApiServer::start(&fixtures, Some("jeton-test"), &[]);
    let (status, api_fix) = api_fixtures.request(
        "POST",
        "/v1/fix",
        Some("jeton-test"),
        Some(&json!({"document": corpus, "dry_run": true})),
    );
    assert_eq!(status, 200, "{api_fix}");
    for payload in [&mcp_fix["structuredContent"], &api_fix] {
        assert_eq!(payload["before"]["score"], cli_fix["before"]["score"]);
        assert_eq!(
            payload["before"]["diagnostics"], cli_fix["before"]["diagnostics"],
            "diagnostics avant correction divergents"
        );
        assert_eq!(payload["after"]["score"], 100);
        assert_eq!(payload["changes"], cli_fix["changes"]);
    }
}

#[test]
fn api_auth_limites_et_export_garde() {
    let examples = workspace().join("examples");
    let defective = load_json(&examples.join("rapport-defectueux.json"));
    let api = ApiServer::start(
        &examples,
        Some("jeton-test"),
        &["--max-body-bytes", "262144"],
    );

    // Health sans jeton.
    let (status, payload) = api.request("GET", "/v1/health", None, None);
    assert_eq!(status, 200);
    assert_eq!(payload["engine"], "pagette");

    // Sans jeton et mauvais jeton : 401.
    let (status, _) = api.request(
        "POST",
        "/v1/audit",
        None,
        Some(&json!({"document": defective})),
    );
    assert_eq!(status, 401);
    let (status, _) = api.request(
        "POST",
        "/v1/audit",
        Some("mauvais"),
        Some(&json!({"document": defective})),
    );
    assert_eq!(status, 401);
    let (status, _) = api.request("GET", "/v1/schema", None, None);
    assert_eq!(status, 401);

    // Schéma et catalogue avec jeton.
    let (status, payload) = api.request("GET", "/v1/schema", Some("jeton-test"), None);
    assert_eq!(status, 200);
    assert_eq!(payload["$id"], "pagette/0.1");
    let (status, payload) = api.request("GET", "/v1/diagnostics", Some("jeton-test"), None);
    assert_eq!(status, 200);
    assert_eq!(payload["diagnostics"].as_array().unwrap().len(), 18);

    // Export gardé : 422, diagnostics joints.
    let (status, payload) = api.request(
        "POST",
        "/v1/export",
        Some("jeton-test"),
        Some(&json!({"document": defective})),
    );
    assert_eq!(status, 422);
    assert_eq!(payload["blocked"], true);
    assert_eq!(payload["diagnostics"][0]["measure"]["overflow_mm"], 26.1);

    // Fix puis export base64.
    let (status, payload) = api.request(
        "POST",
        "/v1/fix",
        Some("jeton-test"),
        Some(&json!({"document": defective})),
    );
    assert_eq!(status, 200, "{payload}");
    let corrected = payload["document"].clone();
    let (status, payload) = api.request(
        "POST",
        "/v1/export",
        Some("jeton-test"),
        Some(&json!({"document": corrected, "to": ["pdf", "docx"]})),
    );
    assert_eq!(status, 200, "{payload}");
    let files = payload["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    assert!(files[0]["content_base64"]
        .as_str()
        .unwrap()
        .starts_with("JVBER")); // %PDF
    assert_eq!(files[1]["name"], "rapport-ventes-2026.docx");

    // Aperçu PNG base64.
    let (status, payload) = api.request(
        "POST",
        "/v1/preview",
        Some("jeton-test"),
        Some(&json!({"document": corrected, "pages": "1"})),
    );
    assert_eq!(status, 200, "{payload}");
    assert!(payload["files"][0]["content_base64"]
        .as_str()
        .unwrap()
        .starts_with("iVBOR")); // PNG

    // Validation invalide : 400 ; corps trop gros : 413 ; route inconnue : 404.
    let (status, _) = api.request(
        "POST",
        "/v1/validate",
        Some("jeton-test"),
        Some(&json!({"document": {"schema": "pagette/0.1", "id": "x"}})),
    );
    assert_eq!(status, 400);
    let gros = format!(
        "{{\"document\":{},\"bourrage\":\"{}\"}}",
        defective,
        "x".repeat(300_000)
    );
    let (status, _) = api.raw("POST", "/v1/audit", Some("jeton-test"), &gros);
    assert_eq!(status, 413);
    let (status, _) = api.request("GET", "/v1/inconnu", Some("jeton-test"), None);
    assert_eq!(status, 404);
}
