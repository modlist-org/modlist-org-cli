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
            .env("MODLIST_UPDATE_URL", &self.url)
            .env("XDG_CACHE_HOME", dir)
            .env("LOCALAPPDATA", dir)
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
            .env("MODLIST_UPDATE_URL", &self.url)
            .env("XDG_CONFIG_HOME", dir)
            .env("APPDATA", dir)
            .env("XDG_CACHE_HOME", dir)
            .env("LOCALAPPDATA", dir)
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
            "/api/mods" if logged_in => json(200, r#"{"mod":{"slug":"quartz","isApproved":true}}"#.into()),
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

    let logo = dir.path().join("logo.svg");
    std::fs::write(&logo, "<svg/>").unwrap();
    let run = server.run_saved(
        dir.path(),
        &[
            "mod",
            "create",
            "quartz@1",
            "-n",
            "Quartz",
            "-s",
            "Test",
            "-g",
            "adofai",
            "-c",
            "ui",
            "--beta",
            "--logo",
            logo.to_str().unwrap(),
            "--notify",
            "none",
            "-f",
            "https://x.io/a.zip",
        ],
    );
    assert!(run.status.success(), "{}", err(&run));
    let sent = server.seen.lock().unwrap().last().unwrap().clone();
    let body: serde_json::Value = serde_json::from_str(&sent.body).unwrap();
    assert_eq!(body["logo"], "data:image/svg+xml;base64,PHN2Zy8+");
    assert_eq!(body["notify"], "none");
    assert_eq!(body["isBeta"], true);
    let run = server.run_saved(dir.path(), &["version", "create", "quartz@2.1.2", "-f", "https://x.io/a.zip"]);
    assert!(run.status.success(), "{}", err(&run));
    let sent = server.seen.lock().unwrap().last().unwrap().clone();
    assert_eq!(serde_json::from_str::<serde_json::Value>(&sent.body).unwrap()["notify"], "ping");
    let run = server.run_saved(dir.path(), &["mod", "edit", "quartz", "--remove-logo"]);
    assert!(run.status.success(), "{}", err(&run));
    let sent = server.seen.lock().unwrap().last().unwrap().clone();
    assert!(sent.line.starts_with("PUT /api/mods/quartz "));
    assert_eq!(sent.body, r#"{"logo":""}"#);
    let args = [
        "version",
        "create",
        "quartz@2.2.0",
        "-b",
        "alpha",
        "-f",
        "umm=https://x.io/a.zip",
        "-m",
        "Fixes",
        "--notify",
        "silent",
    ];
    let run = server.run_saved(dir.path(), &args);
    assert!(run.status.success(), "{}", err(&run));
    assert_eq!(out(&run), format!("{}/mods/quartz\n", server.url));
    assert!(err(&run).contains("Submitted"));
    let sent = server.seen.lock().unwrap().last().unwrap().clone();
    let body: serde_json::Value = serde_json::from_str(&sent.body).unwrap();
    assert_eq!(
        body,
        serde_json::json!({ "version": "2.2.0", "files": [{ "url": "https://x.io/a.zip", "loader": "umm" }],
            "changelog": "Fixes", "branchId": "b", "notify": "silent" })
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

    let run = Command::new(env!("CARGO_BIN_EXE_modlist"))
        .args(["update"])
        .env("MODLIST_UPDATE_URL", "http://example.invalid")
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(1));
    assert!(err(&run).contains("must use https"));
}

#[test]
fn update_check_and_self_update() {
    use sha2::{Digest, Sha256};

    let (archive_name, binary_name) = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => ("modlist-x86_64-unknown-linux-musl.tar.gz", "modlist"),
        ("linux", "aarch64") => ("modlist-aarch64-unknown-linux-musl.tar.gz", "modlist"),
        ("macos", "aarch64") => ("modlist-aarch64-apple-darwin.tar.gz", "modlist"),
        ("macos", "x86_64") => ("modlist-x86_64-apple-darwin.tar.gz", "modlist"),
        ("windows", "x86_64" | "aarch64") => ("modlist-x86_64-pc-windows-msvc.zip", "modlist.exe"),
        other => panic!("Unsupported test platform: {other:?}"),
    };

    let bin_bytes = std::fs::read(env!("CARGO_BIN_EXE_modlist")).unwrap();
    let archive_bytes: Vec<u8> = if archive_name.ends_with(".zip") {
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            writer.start_file(binary_name, opts).unwrap();
            writer.write_all(&bin_bytes).unwrap();
            writer.finish().unwrap();
        }
        cursor.into_inner()
    } else {
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        {
            let mut builder = tar::Builder::new(&mut gz);
            let mut header = tar::Header::new_gnu();
            header.set_size(bin_bytes.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            builder.append_data(&mut header, binary_name, bin_bytes.as_slice()).unwrap();
            builder.finish().unwrap();
        }
        gz.finish().unwrap()
    };

    let mut digest = String::new();
    for b in Sha256::digest(&archive_bytes) {
        digest.push_str(&format!("{b:02x}"));
    }
    let valid_sums = format!("{digest}  {archive_name}\n");
    let bad_sums = format!("{}  {archive_name}\n", "0".repeat(64));

    let latest_tag = Arc::new(Mutex::new("v9.9.9".to_string()));
    let serve_bad_sum = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (tag_state, bad_sum_state) = (latest_tag.clone(), serve_bad_sum.clone());
    let archive_name_s = archive_name.to_string();

    let server = Server::start(move |request, base| {
        let path = request.line.split(' ').nth(1).unwrap();
        let tag = tag_state.lock().unwrap().clone();
        if path == "/releases/latest" {
            return (302, vec![("Location", format!("/releases/tag/{tag}"))], vec![]);
        }
        if path.starts_with("/releases/download/") && path.ends_with("/SHA256SUMS") {
            let body = if bad_sum_state.load(std::sync::atomic::Ordering::SeqCst) {
                bad_sums.as_bytes().to_vec()
            } else {
                valid_sums.as_bytes().to_vec()
            };
            return (200, vec![], body);
        }
        if path.starts_with("/releases/download/") && path.ends_with(&format!("/{archive_name_s}")) {
            return (200, vec![], archive_bytes.clone());
        }
        site(request, base)
    });

    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let bin_dir = dir.path().join("bin");
    std::fs::create_dir_all(&bin_dir).unwrap();
    let copied_exe = bin_dir.join(binary_name);
    std::fs::copy(env!("CARGO_BIN_EXE_modlist"), &copied_exe).unwrap();

    let run_copied = |args: &[&str]| {
        Command::new(&copied_exe)
            .args(args)
            .current_dir(dir.path())
            .env("MODLIST_HOST", &server.url)
            .env("MODLIST_UPDATE_URL", &server.url)
            .env("XDG_CACHE_HOME", &cache)
            .env("LOCALAPPDATA", &cache)
            .env("NO_PROXY", "*")
            .output()
            .unwrap()
    };

    // Non-TTY piped command never requests /releases/latest and prints no update notice
    let run = server.run(dir.path(), &["mod", "list"]);
    assert!(run.status.success(), "{}", err(&run));
    assert!(!server.lines().iter().any(|l| l.contains("/releases/")));
    assert!(!err(&run).contains("available"));

    // Reject invalid pinned version before making any HTTP request
    let before = server.lines().len();
    let run = run_copied(&["update", "bad/ver"]);
    assert_eq!(run.status.code(), Some(1));
    assert_eq!(server.lines().len(), before);

    // `update --check` reports available update and caches state without downloading archive
    let run = run_copied(&["update", "--check"]);
    assert!(run.status.success(), "{}", err(&run));
    assert!(out(&run).contains("A new release of modlist is available:") && out(&run).contains("v9.9.9"));
    assert!(out(&run).contains("modlist update"), "{}", out(&run));
    assert!(!server.lines().iter().any(|l| l.contains("/releases/download/")));
    let state_text = std::fs::read_to_string(cache.join("modlist/update.toml")).unwrap();
    assert!(state_text.contains("latest = \"9.9.9\""), "{state_text}");

    // Cargo-managed binary suggests `cargo install` and refuses self-update unless `--force` is passed
    let run_cargo = |args: &[&str]| {
        Command::new(&copied_exe)
            .args(args)
            .current_dir(dir.path())
            .env("CARGO_HOME", dir.path())
            .env("MODLIST_HOST", &server.url)
            .env("MODLIST_UPDATE_URL", &server.url)
            .env("XDG_CACHE_HOME", &cache)
            .env("LOCALAPPDATA", &cache)
            .env("NO_PROXY", "*")
            .output()
            .unwrap()
    };
    let run = run_cargo(&["update", "--check"]);
    assert!(run.status.success(), "{}", err(&run));
    assert!(out(&run).contains("cargo install modlist"), "{}", out(&run));

    let before = server.lines().len();
    let run = run_cargo(&["update"]);
    assert_eq!(run.status.code(), Some(1));
    assert!(err(&run).contains("managed by Cargo") && err(&run).contains("cargo install modlist"), "{}", err(&run));
    assert_eq!(server.lines().len(), before);

    let run = run_cargo(&["update", "v9.9.9"]);
    assert_eq!(run.status.code(), Some(1));
    assert!(err(&run).contains("cargo install modlist --version 9.9.9"), "{}", err(&run));
    assert_eq!(server.lines().len(), before);

    // Bad checksum fails cleanly, removes temp dir, and leaves binary untouched
    #[cfg(unix)]
    let orig_ino = {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(&copied_exe).unwrap().ino()
    };
    serve_bad_sum.store(true, std::sync::atomic::Ordering::SeqCst);
    let run = run_copied(&["update"]);
    assert_eq!(run.status.code(), Some(1));
    assert!(err(&run).contains("checksum mismatch"), "{}", err(&run));
    assert!(
        !std::fs::read_dir(&bin_dir).unwrap().any(|e| e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".modlist-update."))
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        assert_eq!(std::fs::metadata(&copied_exe).unwrap().ino(), orig_ino);
    }

    // Valid self-update replaces binary, cleans temp dir, and updates cache
    serve_bad_sum.store(false, std::sync::atomic::Ordering::SeqCst);
    let run = run_copied(&["update"]);
    assert!(run.status.success(), "{}", err(&run));
    assert!(err(&run).contains("Updated modlist") && err(&run).contains("v9.9.9"), "{}", err(&run));
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        assert_ne!(std::fs::metadata(&copied_exe).unwrap().ino(), orig_ino);
    }
    assert!(
        !std::fs::read_dir(&bin_dir).unwrap().any(|e| e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".modlist-update."))
    );
    let ver = Command::new(&copied_exe).arg("--version").output().unwrap();
    assert!(ver.status.success());

    // Already up to date when server reports current version
    *latest_tag.lock().unwrap() = format!("v{}", env!("CARGO_PKG_VERSION"));
    let run = run_copied(&["update", "--check"]);
    assert!(run.status.success(), "{}", err(&run));
    assert!(out(&run).contains("is up to date."), "{}", out(&run));

    let before = server.lines().len();
    let run = run_copied(&["update"]);
    assert!(run.status.success(), "{}", err(&run));
    assert!(err(&run).contains("already up to date"), "{}", err(&run));
    assert!(!server.lines()[before..].iter().any(|l| l.contains("/releases/download/")));

    // `--force` reinstalls even on current version (and overrides Cargo detection)
    let run = run_copied(&["update", "--force"]);
    assert!(run.status.success(), "{}", err(&run));
    assert!(err(&run).contains("Reinstalled"), "{}", err(&run));

    let run = run_cargo(&["update", "--force"]);
    assert!(run.status.success(), "{}", err(&run));
    assert!(err(&run).contains("Reinstalled"), "{}", err(&run));
}

#[test]
fn mod_list_pagination_and_safety() {
    let mode = Arc::new(Mutex::new("normal"));
    let mode_state = mode.clone();
    let server = Server::start(move |request, base| {
        let path = request.line.split(' ').nth(1).unwrap();
        if !path.starts_with("/api/mods?") {
            return site(request, base);
        }
        let query = path.split_once('?').map_or("", |(_, q)| q);
        let param = |key: &str| {
            query
                .split('&')
                .find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v.parse::<usize>().unwrap()))
        };
        let req_limit = param("limit").unwrap_or(30);
        let req_page = param("page").unwrap_or(1);
        let current_mode = *mode_state.lock().unwrap();
        if current_mode == "rate_limit" {
            return (429, vec![("Content-Type", "application/json".into())], b"{}".to_vec());
        }
        let make_item = |i: usize| {
            format!(
                r#"{{"_id":"id-{i}","name":"Mod {i}","slug":"mod-{i}","summary":"s","games":["adofai"],"categories":["ui"],"downloads":{i},"isApproved":true,"updatedAt":"2026-10-18T00:00:00Z"}}"#
            )
        };
        let (items, total, effective_limit, total_pages) = match current_mode {
            // Simulates a server that caps page size at 50 even when limit=100 is requested, with an overlapping item between pages
            "capped_with_overlap" => {
                let cap = req_limit.min(50);
                let total = 1200usize;
                let start = if req_page == 1 { 1 } else { (req_page - 1) * cap };
                let items: Vec<String> = (start..start + cap).filter(|&i| i <= total).map(make_item).collect();
                (items, total, cap, total.div_ceil(cap))
            }
            // Simulates a broken server that ignores `page=` and always returns page 1
            "stuck_page" => {
                let cap = req_limit.min(20);
                let items: Vec<String> = (1..=cap).map(make_item).collect();
                (items, 1000, cap, 50)
            }
            _ => {
                let total = 1200usize;
                let start = (req_page - 1) * req_limit + 1;
                let items: Vec<String> = (start..start + req_limit).filter(|&i| i <= total).map(make_item).collect();
                (items, total, req_limit, total.div_ceil(req_limit))
            }
        };
        let body = format!(
            r#"{{"mods":[{}],"pagination":{{"page":{req_page},"limit":{effective_limit},"total":{total},"totalPages":{total_pages}}}}}"#,
            items.join(",")
        );
        (200, vec![("Content-Type", "application/json".into())], body.into_bytes())
    });

    let dir = tempfile::tempdir().unwrap();

    // Limit > 1000 is refused before any HTTP request
    let before = server.lines().len();
    let run = server.run(dir.path(), &["mod", "list", "-L", "1001"]);
    assert_eq!(run.status.code(), Some(2));
    assert!(err(&run).contains("between 1 and 1000"), "{}", err(&run));
    assert_eq!(server.lines().len(), before);

    // --page > 1 with --limit > 100 is refused before any HTTP request
    let run = server.run(dir.path(), &["mod", "list", "--page", "2", "-L", "150"]);
    assert_eq!(run.status.code(), Some(1));
    assert!(err(&run).contains("--page can only be used with --limit up to 100"), "{}", err(&run));
    assert_eq!(server.lines().len(), before);

    // --page 2 fetches a single page directly (items 31..=60)
    let run = server.run(dir.path(), &["mod", "list", "--page", "2"]);
    assert!(run.status.success(), "{}", err(&run));
    let text = out(&run);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 30);
    assert!(lines[0].starts_with("mod-31\t"), "{}", lines[0]);
    assert!(lines[29].starts_with("mod-60\t"), "{}", lines[29]);
    assert_eq!(server.lines().len(), before + 1);
    assert!(server.lines().last().unwrap().contains("limit=30&page=2"));

    // Multi-page fetch handles server page-size caps below 100 and deduplicates overlapping items
    *mode.lock().unwrap() = "capped_with_overlap";
    let before = server.lines().len();
    let run = server.run(dir.path(), &["mod", "list", "-L", "120"]);
    assert!(run.status.success(), "{}", err(&run));
    let text = out(&run);
    let slugs: Vec<&str> = text.lines().map(|l| l.split('\t').next().unwrap()).collect();
    assert_eq!(slugs.len(), 120);
    assert_eq!(slugs[0], "mod-1");
    assert_eq!(slugs[119], "mod-120");
    let unique: std::collections::HashSet<_> = slugs.iter().copied().collect();
    assert_eq!(unique.len(), 120, "duplicates must be removed");
    assert_eq!(server.lines().len() - before, 3);

    // Broken server repeating page 1 terminates cleanly without looping forever
    *mode.lock().unwrap() = "stuck_page";
    let before = server.lines().len();
    let run = server.run(dir.path(), &["mod", "list", "-L", "200"]);
    assert!(run.status.success(), "{}", err(&run));
    assert_eq!(out(&run).lines().count(), 20);
    assert_eq!(server.lines().len() - before, 2);

    // HTTP 429 reports a clear rate-limit error
    *mode.lock().unwrap() = "rate_limit";
    let run = server.run(dir.path(), &["mod", "list"]);
    assert_eq!(run.status.code(), Some(1));
    assert!(err(&run).contains("Too many requests"), "{}", err(&run));
}

#[test]
fn branch_management_and_sync() {
    const SYNCED_MOD: &str = r#"{ "mod": {
      "_id": "1", "name": "Quartz", "slug": "quartz", "summary": "Mod", "description": "",
      "games": ["adofai"], "categories": ["ui"], "downloads": 10, "isApproved": true,
      "defaultBranchId": "m", "betaBranchId": "b", "updatedAt": "2026-12-10T13:00:00Z",
      "branches": [
        { "_id": "m", "name": "main", "isDefault": true },
        { "_id": "b", "name": "alpha", "isBeta": true, "syncedBranchId": "m" }
      ],
      "versions": [
        { "_id": "v3", "branchId": "m", "version": "3.0.0", "isApproved": true, "files": [{ "index": 0, "loader": "melonloader" }] },
        { "_id": "v2", "branchId": "b", "version": "3.0.0-alpha-10", "isApproved": true, "isBeta": true, "files": [{ "index": 0 }] }
      ] }, "latestVersion": null }"#;

    let server = Server::start(move |request, base| {
        let path = request.line.split(' ').nth(1).unwrap();
        let json =
            |status, body: &str| (status, vec![("Content-Type", "application/json".into())], body.as_bytes().to_vec());
        match path {
            "/api/mods/quartz" => json(200, SYNCED_MOD),
            "/api/mods/quartz/branches" if request.line.starts_with("POST ") => {
                json(200, r#"{"success":true,"branch":{"_id":"n","name":"nightly"}}"#)
            }
            "/api/mods/quartz/branches/b"
                if request.line.starts_with("PUT ") || request.line.starts_with("DELETE ") =>
            {
                json(200, r#"{"success":true}"#)
            }
            _ => site(request, base),
        }
    });
    let dir = tempfile::tempdir().unwrap();

    // Synced alpha branch lists and resolves main's newer 3.0.0
    let run = server.run(dir.path(), &["branch", "list", "quartz"]);
    assert!(run.status.success(), "{}", err(&run));
    assert_eq!(out(&run), "main\tdefault\t\t3.0.0\t\nalpha\tbeta\tmain\t3.0.0\t\n");

    let run = server.run(dir.path(), &["version", "view", "quartz", "-b", "alpha"]);
    assert!(run.status.success(), "{}", err(&run));
    assert!(out(&run).contains("version:\t3.0.0\nbranch:\tmain\n"), "{}", out(&run));

    let run = server.run(dir.path(), &["version", "list", "quartz", "-b", "alpha", "--json", "version,branch"]);
    assert_eq!(
        out(&run),
        "[{\"version\":\"3.0.0\",\"branch\":\"main\"},{\"version\":\"3.0.0-alpha-10\",\"branch\":\"alpha\"}]\n"
    );

    // Branch edit sends syncedBranchId (and null on --no-sync)
    let run = server.run(dir.path(), &["branch", "edit", "quartz", "-b", "alpha", "--sync", "main", "--set-beta"]);
    assert!(run.status.success(), "{}", err(&run));
    let sent = server.seen.lock().unwrap().last().unwrap().clone();
    assert!(sent.line.starts_with("PUT /api/mods/quartz/branches/b "));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&sent.body).unwrap(),
        serde_json::json!({ "isBeta": true, "syncedBranchId": "m" })
    );

    let run = server.run(dir.path(), &["branch", "edit", "quartz", "-b", "alpha", "--no-sync"]);
    assert!(run.status.success(), "{}", err(&run));
    let sent = server.seen.lock().unwrap().last().unwrap().clone();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&sent.body).unwrap(),
        serde_json::json!({ "syncedBranchId": null })
    );

    // Branch create and delete
    let run = server.run(dir.path(), &["branch", "create", "quartz", "-n", "nightly"]);
    assert!(run.status.success(), "{}", err(&run));
    let run = server.run(dir.path(), &["branch", "delete", "quartz", "-b", "alpha"]);
    assert!(run.status.success(), "{}", err(&run));
    assert!(server.lines().last().unwrap().starts_with("DELETE /api/mods/quartz/branches/b "));

    // Empty edit fails before calling server
    let before = server.lines().len();
    let run = server.run(dir.path(), &["branch", "edit", "quartz", "-b", "alpha"]);
    assert_eq!(run.status.code(), Some(1));
    assert_eq!(server.lines().len(), before);
}

#[test]
fn completions() {
    for shell in ["bash", "zsh", "fish", "powershell"] {
        let run = Command::new(env!("CARGO_BIN_EXE_modlist")).args(["completion", shell]).output().unwrap();
        assert!(run.status.success() && out(&run).contains("modlist"), "{shell}");
    }
}
