//! Runs the real binary against a local server, so the live site's download counts stay untouched.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

type Reply = (u16, Vec<(&'static str, String)>, Vec<u8>);

#[derive(Clone, Debug)]
struct Request {
    line: String,
    authorization: Option<String>,
    user_agent: String,
    body: String,
}

struct Server {
    url: String,
    seen: Arc<Mutex<Vec<Request>>>,
}

impl Server {
    fn start(handler: impl Fn(&Request, &str) -> Reply + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (log, base) = (seen.clone(), url.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    continue;
                }
                let mut request = Request {
                    line: line.trim().into(),
                    authorization: None,
                    user_agent: String::new(),
                    body: String::new(),
                };
                let mut length = 0;
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    let Some((name, value)) = header.trim().split_once(':') else { break };
                    match name.to_lowercase().as_str() {
                        "authorization" => request.authorization = Some(value.trim().into()),
                        "user-agent" => request.user_agent = value.trim().into(),
                        "content-length" => length = value.trim().parse().unwrap(),
                        _ => {}
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                request.body = String::from_utf8(body).unwrap();
                let (status, headers, body) = handler(&request, &base);
                log.lock().unwrap().push(request);
                let mut head = format!("HTTP/1.1 {status} X\r\nConnection: close\r\n");
                if !headers.iter().any(|(name, _)| *name == "Content-Length") {
                    head.push_str(&format!("Content-Length: {}\r\n", body.len()));
                }
                for (name, value) in headers {
                    head.push_str(&format!("{name}: {value}\r\n"));
                }
                let _ = stream.write_all(format!("{head}\r\n").as_bytes()).and_then(|()| stream.write_all(&body));
            }
        });
        Self { url, seen }
    }

    fn run(&self, dir: &Path, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_modlist"))
            .args(args)
            .current_dir(dir)
            .env("MODLIST_HOST", &self.url)
            .env("MODLIST_TOKEN", "secret")
            .env("NO_PROXY", "*")
            .env("LANG", "ko_KR.UTF-8")
            .output()
            .unwrap()
    }

    /// Without MODLIST_TOKEN, so the token `auth login` saves in `dir` is used.
    fn run_saved(&self, dir: &Path, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_modlist"))
            .args(args)
            .current_dir(dir)
            .env("MODLIST_HOST", &self.url)
            .env_remove("MODLIST_TOKEN")
            .env("XDG_CONFIG_HOME", dir)
            .env("APPDATA", dir)
            .env("NO_PROXY", "*")
            .output()
            .unwrap()
    }

    fn lines(&self) -> Vec<String> {
        self.seen.lock().unwrap().iter().map(|r| r.line.clone()).collect()
    }
}

const MOD: &str = r#"{ "mod": {
  "_id": "1", "name": "Quartz\u001b[31m", "slug": "quartz", "summary": "Sum\tmary", "description": "About",
  "translations": { "ko-KR": { "summary": "translated" } },
  "games": ["adofai"], "categories": ["ui"], "downloads": 1234, "isApproved": true,
  "defaultBranchId": "m", "betaBranchId": "b", "updatedAt": "2026-10-18T03:32:45.556Z",
  "branches": [{ "_id": "m", "name": "main", "isDefault": true }, { "_id": "b", "name": "alpha", "isBeta": true }],
  "versions": [
    { "_id": "v3", "branchId": "b", "version": "3.0-a1", "isApproved": true, "isBeta": true, "files": [{ "index": 0 }] },
    { "_id": "v2", "branchId": "m", "version": "2.1.1", "isApproved": true, "changelog": "Fixes",
      "files": [{ "index": 0, "loader": "umm" }, { "index": 1, "loader": "melonloader", "platform": "windows" }] },
    { "_id": "v1", "branchId": "m", "version": "2.1.0", "isApproved": false, "files": [{ "index": 0 }] }
  ] }, "latestVersion": null }"#;

fn site(request: &Request, base: &str) -> Reply {
    let path = request.line.split(' ').nth(1).unwrap();
    let json =
        |status, body: &str| (status, vec![("Content-Type", "application/json".into())], body.as_bytes().to_vec());
    if path.starts_with("/api/mods/quartz/download") {
        // A different host name, so a leaked token would show
        let host = base.replace("127.0.0.1", "localhost");
        return (302, vec![("Location", format!("{host}/cdn/Quartz%20ML.zip"))], vec![]);
    }
    match path {
        "/api/mods/quartz" => json(200, MOD),
        "/api/mods/denied" => json(401, r#"{"statusMessage":"no"}"#),
        "/cdn/Quartz%20ML.zip" => (200, vec![], b"PK\x03\x04data".to_vec()),
        p if p.starts_with("/api/mods?") => {
            let item = MOD.trim_start_matches("{ \"mod\": ").rsplit_once(", \"latestVersion\"").unwrap().0;
            json(200, &format!(r#"{{"mods":[{item}],"pagination":{{"total":1}}}}"#))
        }
        "/api/echo" => {
            json(200, &format!("{{\"body\":{}}}", if request.body.is_empty() { "null" } else { &request.body }))
        }
        _ => json(404, r#"{"statusCode":404,"statusMessage":"Mod not found."}"#),
    }
}

fn out(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn err(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn lists_are_tab_separated_and_english() {
    let (server, dir) = (Server::start(site), tempfile::tempdir().unwrap());
    let run = server.run(dir.path(), &["mod", "list", "-g", "adofai", "-c", "ui", "key viewer"]);
    assert_eq!(out(&run), "quartz\tQuartz[31m\t2.1.1\t1234\tadofai\t2026-10-18T03:32:45.556Z\n");
    let line = &server.lines()[0];
    for part in ["sortBy=downloads_desc", "limit=30", "search=key+viewer", "game=adofai", "categories=ui"] {
        assert!(line.contains(part), "{line}");
    }
    let view = out(&server.run(dir.path(), &["mod", "view", "quartz"]));
    assert!(view.contains("summary:\tSum mary\n") && view.contains("game:\tA Dance of Fire and Ice\n"), "{view}");
    assert!(!view.contains("translated") && !view.contains('\u{1b}'), "{view}");
}

#[test]
fn json_and_jq() {
    let (server, dir) = (Server::start(site), tempfile::tempdir().unwrap());
    let run = server.run(dir.path(), &["mod", "view", "quartz", "--json", "slug,downloads"]);
    assert_eq!(out(&run), "{\"slug\":\"quartz\",\"downloads\":1234}\n");
    let run = server.run(dir.path(), &["version", "list", "quartz", "--json", "version,branch", "-q", ".[] | .branch"]);
    assert_eq!(out(&run), "alpha\nmain\nmain\n");

    let before = server.lines().len();
    let run = server.run(dir.path(), &["mod", "list", "--json", "nope"]);
    assert_eq!(run.status.code(), Some(1));
    assert!(err(&run).contains("Unknown --json field \"nope\"") && err(&run).contains("\n  slug"));
    assert_eq!(server.lines().len(), before, "unknown fields are refused before any request");
}

#[test]
fn project_file_names_the_mod() {
    let (server, dir) = (Server::start(site), tempfile::tempdir().unwrap());
    let run = server.run(dir.path(), &["version", "view"]);
    assert!(err(&run).contains("Which mod?"));
    std::fs::write(dir.path().join(".modlist.toml"), "mod = \"quartz\"\nbranch = \"alpha\"\n").unwrap();
    assert!(out(&server.run(dir.path(), &["version", "view"])).contains("version:\t3.0-a1\nbranch:\talpha\n"));
    assert!(out(&server.run(dir.path(), &["version", "view", "-b", "main"])).contains("version:\t2.1.1\n"));
    assert_eq!(out(&server.run(dir.path(), &["browse", "-n"])), format!("{}/mods/quartz\n", server.url));
}

#[test]
fn downloads_once_and_keeps_the_token() {
    let (server, dir) = (Server::start(site), tempfile::tempdir().unwrap());
    let run = server.run(dir.path(), &["download", "quartz", "-l", "melonloader", "-p", "windows"]);
    assert!(run.status.success(), "{}", err(&run));
    assert_eq!(std::fs::read(dir.path().join("Quartz ML.zip")).unwrap(), b"PK\x03\x04data");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "no partial file is left");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.path().join("Quartz ML.zip")).unwrap().permissions().mode();
        assert_eq!(mode & 0o400, 0o400);
        assert_ne!(mode & 0o777, 0o600, "not left private");
    }

    let seen = server.seen.lock().unwrap().clone();
    let counted: Vec<_> = seen.iter().filter(|r| r.line.contains("/download")).collect();
    assert_eq!(counted.len(), 1);
    assert!(counted[0].line.contains("version=2.1.1&branch=m&file=1"), "{}", counted[0].line);
    for request in &seen {
        let expected = request.line.contains("/api/").then(|| "Bearer secret".to_string());
        assert_eq!(request.authorization, expected, "{}", request.line);
        assert!(request.user_agent.starts_with("modlist-cli/"));
    }
}

#[test]
fn downloads_do_not_overwrite() {
    let (server, dir) = (Server::start(site), tempfile::tempdir().unwrap());
    let path = dir.path().join("mine.zip");
    std::fs::write(&path, "mine").unwrap();
    let args = ["download", "quartz@v2.1.1", "-f", "0", "-O", "mine.zip"];
    let run = server.run(dir.path(), &args);
    assert_eq!(run.status.code(), Some(1));
    assert!(err(&run).contains("already exists"));
    assert!(!server.lines().iter().any(|l| l.contains("/download")), "refused before it counts");
    assert_eq!(std::fs::read(&path).unwrap(), b"mine");
    assert!(server.run(dir.path(), &[&args[..], &["--clobber"]].concat()).status.success());
    assert_eq!(std::fs::read(&path).unwrap(), b"PK\x03\x04data");
    assert_eq!(server.run(dir.path(), &["download", "quartz", "-f", "0", "-O", "-"]).stdout, b"PK\x03\x04data");
}

#[test]
fn downloads_that_cannot_be_right_fail() {
    let (server, dir) = (Server::start(site), tempfile::tempdir().unwrap());
    for (args, message) in [
        (
            vec!["download", "quartz", "-l", "bepinex"],
            "Pick one with --file:\n  0  Unity Mod Manager\n  1  MelonLoader · Windows",
        ),
        (vec!["download", "quartz", "-f", "9"], "No file matches"),
        (vec!["download", "quartz@2.1.0"], "not approved yet"),
        (vec!["download", "quartz@9"], "Version \"9\" not found"),
        (vec!["download", "quartz", "-b", "nope"], "Branches: main, alpha"),
        (vec!["download", "none"], "could not be found"),
    ] {
        let run = server.run(dir.path(), &args);
        assert_eq!(run.status.code(), Some(1), "{args:?}");
        assert!(err(&run).contains(message), "{args:?}: {}", err(&run));
    }

    for (headers, body) in [
        (vec![("Content-Type", "text/html; charset=utf-8".to_string())], "<html>"),
        (vec![("Content-Length", "100".to_string())], "cut short"),
    ] {
        let server = Server::start(move |request, base| {
            if request.line.contains("/cdn/") { (200, headers.clone(), body.into()) } else { site(request, base) }
        });
        let run = server.run(dir.path(), &["download", "quartz", "-f", "0"]);
        assert_eq!(run.status.code(), Some(1));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "nothing is left behind");
    }
}

#[test]
fn raw_api() {
    let (server, dir) = (Server::start(site), tempfile::tempdir().unwrap());
    let run = server.run(dir.path(), &["api", "/api/mods/quartz", "-q", ".mod.slug"]);
    assert_eq!(out(&run), "quartz\n");
    let run = server.run(dir.path(), &["api", "echo", "-F", "n=1", "-f", "s=1", "-q", ".body"]);
    assert_eq!(out(&run), "{\"n\":1,\"s\":\"1\"}\n");
    assert!(server.lines().last().unwrap().starts_with("POST /api/echo "));
    server.run(dir.path(), &["api", "echo", "-X", "get", "-f", "q=a b"]);
    assert!(server.lines().last().unwrap().starts_with("GET /api/echo?q=a+b "));
    let run = server.run(dir.path(), &["api", "mods/none", "-q", ".x.y"]);
    assert_eq!(run.status.code(), Some(1));
    assert!(out(&run).contains("\"statusCode\":404") && err(&run).contains("Mod not found. (HTTP 404)"));
    assert_eq!(server.run(dir.path(), &["api", "mods/denied"]).status.code(), Some(4));
    assert!(err(&server.run(dir.path(), &["api", "../x"])).contains("must stay under"));
}

#[test]
fn login_then_publish() {
    let polls = std::sync::atomic::AtomicUsize::new(0);
    let server = Server::start(move |request, base| {
        let path = request.line.split(' ').nth(1).unwrap();
        let json =
            |status, body: String| (status, vec![("Content-Type", "application/json".into())], body.into_bytes());
        let logged_in = request.authorization.as_deref() == Some("Bearer tok");
        match path {
            "/api/auth/device/code" => json(
                200,
                format!(
                    r#"{{"device_code":"dc","user_code":"BCDF-GHJK","verification_uri":"{base}/device",
                    "verification_uri_complete":"{base}/device?code=BCDF-GHJK","expires_in":900,"interval":1}}"#
                ),
            ),
            "/api/auth/device/token" if !request.body.contains("\"dc\"") => {
                json(400, r#"{"error":"invalid_request"}"#.into())
            }
            "/api/auth/device/token" if polls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 => {
                json(400, r#"{"error":"authorization_pending"}"#.into())
            }
            "/api/auth/device/token" => json(200, r#"{"access_token":"tok","token_type":"Bearer"}"#.into()),
            "/api/auth/me" if logged_in => {
                json(200, r#"{"user":{"id":"u","username":"sq","globalName":"Square"}}"#.into())
            }
            "/api/auth/me" => json(200, r#"{"user":null}"#.into()),
            "/api/mods/quartz/versions" if logged_in => {
                json(200, r#"{"success":true,"version":{"isApproved":false}}"#.into())
            }
            _ => site(request, base),
        }
    });
    let dir = tempfile::tempdir().unwrap();

    let run = server.run_saved(dir.path(), &["auth", "login"]);
    assert!(run.status.success(), "{}", err(&run));
    assert!(err(&run).contains("BCDF-GHJK") && err(&run).contains("as Square"), "{}", err(&run));
    let saved = dir.path().join("modlist/tokens.toml");
    assert!(std::fs::read_to_string(&saved).unwrap().contains(&format!("\"{}\" = \"tok\"", server.url)));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&saved).unwrap().permissions().mode() & 0o777, 0o600);
    }
    assert!(out(&server.run_saved(dir.path(), &["auth", "status"])).contains("as Square (@sq)"));

    let args = ["version", "create", "quartz@2.2.0", "-b", "alpha", "-f", "umm=https://x.io/a.zip", "-m", "Fixes"];
    let run = server.run_saved(dir.path(), &args);
    assert!(run.status.success(), "{}", err(&run));
    assert_eq!(out(&run), format!("{}/mods/quartz\n", server.url));
    assert!(err(&run).contains("Submitted"));
    let sent = server.seen.lock().unwrap().last().unwrap().clone();
    let body: serde_json::Value = serde_json::from_str(&sent.body).unwrap();
    assert_eq!(
        body,
        serde_json::json!({ "version": "2.2.0", "files": [{ "url": "https://x.io/a.zip", "loader": "umm" }],
            "changelog": "Fixes", "branchId": "b" })
    );

    let before = server.lines().len();
    let run = server.run_saved(dir.path(), &["version", "create", "quartz@2.3", "-f", "./a.zip"]);
    assert!(err(&run).contains("does not host files"));
    assert_eq!(server.lines().len(), before, "a bad file is refused before any request");

    assert!(server.run_saved(dir.path(), &["auth", "logout"]).status.success());
    assert_eq!(server.run_saved(dir.path(), &["auth", "status"]).status.code(), Some(4));
}

#[test]
fn plain_http_is_refused_elsewhere() {
    let run = Command::new(env!("CARGO_BIN_EXE_modlist"))
        .args(["mod", "list"])
        .env("MODLIST_HOST", "http://example.invalid")
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(1));
    assert!(err(&run).contains("must use https"));
}

#[test]
fn completions() {
    for shell in ["bash", "zsh", "fish", "powershell"] {
        let run = Command::new(env!("CARGO_BIN_EXE_modlist")).args(["completion", shell]).output().unwrap();
        assert!(run.status.success() && out(&run).contains("modlist"), "{shell}");
    }
}
