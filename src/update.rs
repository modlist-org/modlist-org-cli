//! Self-update and PowerShell-style periodic release notifications.

use std::cmp::Ordering;
use std::fs;
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use reqwest::blocking::{Client, Response};
use reqwest::{StatusCode, Url, header, redirect};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::cli::{AuthCommand, Command};
use crate::config;
use crate::output;
use crate::style::{Tone, accent, bold_tone, muted};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const CRATE_NAME: &str = env!("CARGO_PKG_NAME");

const USER_AGENT: &str = concat!("modlist-cli/", env!("CARGO_PKG_VERSION"));
const CHECK_INTERVAL: u64 = 24 * 60 * 60;
const NOTIFY_INTERVAL: u64 = 24 * 60 * 60;
const NOTIFIER_BUDGET: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Vec<PreId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PreId {
    Num(u64),
    Text(String),
}

impl Ord for PreId {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Num(a), Self::Num(b)) => a.cmp(b),
            (Self::Num(_), Self::Text(_)) => Ordering::Less,
            (Self::Text(_), Self::Num(_)) => Ordering::Greater,
            (Self::Text(a), Self::Text(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreId {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch)).then_with(|| {
            match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            }
        })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Strip an optional leading `v`/`V` and validate SemVer 2.0.0 syntax.
pub fn normalize_version(raw: &str) -> Result<String> {
    let clean = raw.strip_prefix(['v', 'V']).unwrap_or(raw);
    parse_version(clean)?;
    Ok(clean.to_string())
}

fn parse_version(raw: &str) -> Result<Version> {
    if raw.is_empty() {
        bail!("Invalid version: {raw}");
    }
    let (core_and_pre, build) = match raw.split_once('+') {
        Some((head, meta)) => (head, Some(meta)),
        None => (raw, None),
    };
    if let Some(meta) = build
        && (meta.is_empty() || meta.split('.').any(|seg| !is_ident(seg)))
    {
        bail!("Invalid version: {raw}");
    }

    let (core, pre_str) = match core_and_pre.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (core_and_pre, None),
    };

    let mut parts = core.split('.');
    let major = parse_core_num(parts.next(), raw)?;
    let minor = parse_core_num(parts.next(), raw)?;
    let patch = parse_core_num(parts.next(), raw)?;
    if parts.next().is_some() {
        bail!("Invalid version: {raw}");
    }

    let pre = match pre_str {
        Some(s) => s
            .split('.')
            .map(|seg| {
                if !is_ident(seg) {
                    bail!("Invalid version: {raw}");
                }
                if seg.bytes().all(|b| b.is_ascii_digit()) {
                    if seg.len() > 1 && seg.starts_with('0') {
                        bail!("Invalid version: {raw}");
                    }
                    let n = seg.parse::<u64>().map_err(|_| anyhow!("Invalid version: {raw}"))?;
                    Ok(PreId::Num(n))
                } else {
                    Ok(PreId::Text(seg.to_string()))
                }
            })
            .collect::<Result<Vec<_>>>()?,
        None => Vec::new(),
    };

    Ok(Version { major, minor, patch, pre })
}

fn parse_core_num(part: Option<&str>, raw: &str) -> Result<u64> {
    let part = part.ok_or_else(|| anyhow!("Invalid version: {raw}"))?;
    if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) || (part.len() > 1 && part.starts_with('0')) {
        bail!("Invalid version: {raw}");
    }
    part.parse::<u64>().map_err(|_| anyhow!("Invalid version: {raw}"))
}

fn is_ident(seg: &str) -> bool {
    !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

pub fn is_newer(current: &str, candidate: &str) -> bool {
    let Ok(cur_norm) = normalize_version(current) else { return false };
    let Ok(cand_norm) = normalize_version(candidate) else { return false };
    match (parse_version(&cand_norm), parse_version(&cur_norm)) {
        (Ok(cand), Ok(cur)) => cand > cur,
        _ => false,
    }
}

fn join_segments(base: &Url, segments: &[&str]) -> Url {
    let mut url = base.clone();
    url.set_query(None);
    url.set_fragment(None);
    if let Ok(mut path) = url.path_segments_mut() {
        path.pop_if_empty().extend(segments);
    }
    url
}

pub fn release_page_url(repo: &Url, version: &str) -> Url {
    let tag = format!("v{version}");
    join_segments(repo, &["releases", "tag", &tag])
}

pub fn release_asset_url(repo: &Url, version: &str, file: &str) -> Url {
    let tag = format!("v{version}");
    join_segments(repo, &["releases", "download", &tag, file])
}

pub fn fetch_latest_version(repo: &Url, connect_timeout: Duration, timeout: Duration) -> Result<Option<String>> {
    let client = Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(connect_timeout)
        .timeout(timeout)
        .redirect(redirect::Policy::none())
        .build()?;
    let url = join_segments(repo, &["releases", "latest"]);
    let host = url.host_str().unwrap_or("the update server").to_string();
    let response = client.get(url).send().map_err(|e| anyhow!("Cannot reach {host}: {}", root_cause(&e)))?;
    let status = response.status();
    if status.is_redirection() {
        let Some(location) = response.headers().get(header::LOCATION).and_then(|v| v.to_str().ok()) else {
            return Ok(None);
        };
        let dest = response.url().join(location).context("The update server sent an invalid redirect")?;
        let Some((_, tag)) = dest.path().split_once("/releases/tag/") else {
            return Ok(None);
        };
        let tag = tag.trim_end_matches('/');
        if tag.is_empty() {
            return Ok(None);
        }
        return normalize_version(tag).map(Some);
    }
    if status == StatusCode::OK {
        return Ok(None);
    }
    bail!("{host} refused the request (HTTP {})", status.as_u16())
}

#[derive(Serialize, Deserialize, Default, Debug, Clone, PartialEq, Eq)]
pub struct UpdateState {
    pub checked_at: Option<u64>,
    pub latest: Option<String>,
    pub notified_at: Option<u64>,
    pub notified_version: Option<String>,
}

impl UpdateState {
    pub fn should_check(&self, now: u64) -> bool {
        self.checked_at.is_none_or(|t| now.saturating_sub(t) >= CHECK_INTERVAL)
    }

    pub fn should_notify(&self, current: &str, now: u64) -> Option<&str> {
        let latest = self.latest.as_deref()?;
        if !is_newer(current, latest) {
            return None;
        }
        let suppressed = self.notified_version.as_deref() == Some(latest)
            && self.notified_at.is_some_and(|t| now.saturating_sub(t) < NOTIFY_INTERVAL);
        (!suppressed).then_some(latest)
    }
}

fn state_path() -> Result<PathBuf> {
    Ok(config::cache_dir()?.join("update.toml"))
}

pub fn load_state_at(path: &Path) -> UpdateState {
    fs::read_to_string(path).ok().and_then(|text| toml::from_str(&text).ok()).unwrap_or_default()
}

pub fn save_state_at(path: &Path, state: &UpdateState) -> Result<()> {
    let dir = path.parent().context("Invalid cache directory")?;
    fs::create_dir_all(dir).with_context(|| format!("Cannot create {}", dir.display()))?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(toml::to_string(state)?.as_bytes())?;
    file.persist(path).with_context(|| format!("Cannot write {}", path.display()))?;
    Ok(())
}

pub fn record_latest(latest: Option<&str>) {
    let Ok(path) = state_path() else { return };
    let mut state = load_state_at(&path);
    state.checked_at = Some(now_secs());
    if let Some(version) = latest {
        state.latest = Some(version.to_string());
    }
    let _ = save_state_at(&path, &state);
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub fn cargo_install_command(version: Option<&str>) -> String {
    match version {
        Some(ver) => format!("cargo install {CRATE_NAME} --version {ver}"),
        None => format!("cargo install {CRATE_NAME}"),
    }
}

fn cargo_bin_dir() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("CARGO_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(home).join("bin"));
    }
    let home = if cfg!(windows) {
        std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))
    } else {
        std::env::var_os("HOME")
    }
    .filter(|v| !v.is_empty())?;
    Some(PathBuf::from(home).join(".cargo").join("bin"))
}

fn is_in_dir(exe: &Path, dir: &Path) -> bool {
    let Ok(dir) = fs::canonicalize(dir) else { return false };
    let exe = fs::canonicalize(exe).unwrap_or_else(|_| exe.to_path_buf());
    exe.parent().is_some_and(|parent| parent == dir)
}

pub fn is_cargo_managed() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let Some(cargo_bin) = cargo_bin_dir() else { return false };
    is_in_dir(&exe, &cargo_bin)
}

pub fn format_notice(current: &str, latest: &str, url: &Url) -> String {
    let cmd = if is_cargo_managed() { cargo_install_command(None) } else { "modlist update".to_string() };
    format_notice_with_command(current, latest, url, &cmd)
}

fn format_notice_with_command(current: &str, latest: &str, url: &Url, update_cmd: &str) -> String {
    let heading = bold_tone(Tone::Warning, "A new release of modlist is available:");
    let cur = muted(&format!("v{current}"));
    let next = bold_tone(Tone::Success, &format!("v{latest}"));
    let cmd = accent(update_cmd);
    let link = muted(url.as_str());
    format!("{heading} {cur} → {next}\nRun {cmd}, or see {link}")
}

pub struct Notifier {
    inner: Option<ActiveNotifier>,
}

struct ActiveNotifier {
    state_path: PathBuf,
    repo: Url,
    state: UpdateState,
    rx: Option<Receiver<Result<Option<String>>>>,
    started: Instant,
}

fn env_truthy(name: &str) -> bool {
    let Some(value) = std::env::var_os(name) else { return false };
    let value = value.to_string_lossy();
    let trimmed = value.trim();
    !trimmed.is_empty() && trimmed != "0" && !trimmed.eq_ignore_ascii_case("false")
}

fn notifier_disabled() -> bool {
    env_truthy("CI") || env_truthy("MODLIST_NO_UPDATE_NOTIFIER")
}

fn eligible_command(command: &Command) -> bool {
    !matches!(command, Command::Update(_) | Command::Completion { .. } | Command::Auth(AuthCommand::Token))
}

impl Notifier {
    pub fn start(command: &Command) -> Self {
        if !eligible_command(command)
            || notifier_disabled()
            || !io::stdout().is_terminal()
            || !io::stderr().is_terminal()
        {
            return Self { inner: None };
        }
        let Ok(state_path) = state_path() else { return Self { inner: None } };
        let Ok(repo) = config::update_repo_url() else { return Self { inner: None } };
        let state = load_state_at(&state_path);
        let now = now_secs();
        let rx = if state.should_check(now) {
            let (tx, rx) = mpsc::channel();
            let repo_for_thread = repo.clone();
            std::thread::spawn(move || {
                let result = fetch_latest_version(&repo_for_thread, Duration::from_secs(2), Duration::from_secs(3));
                let _ = tx.send(result);
            });
            Some(rx)
        } else {
            None
        };
        Self { inner: Some(ActiveNotifier { state_path, repo, state, rx, started: Instant::now() }) }
    }

    pub fn finish(self) {
        let Some(mut active) = self.inner else { return };
        let now = now_secs();
        let mut dirty = false;

        if let Some(rx) = active.rx {
            let remaining = NOTIFIER_BUDGET.saturating_sub(active.started.elapsed());
            match rx.recv_timeout(remaining) {
                Ok(Ok(Some(version))) => {
                    active.state.checked_at = Some(now);
                    active.state.latest = Some(version);
                    dirty = true;
                }
                Ok(Ok(None)) | Ok(Err(_)) => {
                    active.state.checked_at = Some(now);
                    dirty = true;
                }
                Err(_) => {}
            }
        }

        if let Some(latest) = active.state.should_notify(CURRENT_VERSION, now).map(str::to_string) {
            let url = release_page_url(&active.repo, &latest);
            output::note(&format!("\n{}", format_notice(CURRENT_VERSION, &latest, &url)));
            active.state.notified_at = Some(now);
            active.state.notified_version = Some(latest);
            dirty = true;
        }

        if dirty {
            let _ = save_state_at(&active.state_path, &active.state);
        }
    }
}

pub fn release_target() -> Result<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Ok("x86_64-unknown-linux-musl"),
        ("linux", "aarch64") => Ok("aarch64-unknown-linux-musl"),
        ("macos", "aarch64") => Ok("aarch64-apple-darwin"),
        ("macos", "x86_64") => Ok("x86_64-apple-darwin"),
        ("windows", "x86_64" | "aarch64") => Ok("x86_64-pc-windows-msvc"),
        (os, arch) => bail!("There is no prebuilt release for {os}/{arch}."),
    }
}

pub fn archive_and_binary(target: &str) -> (String, &'static str) {
    if target.contains("-windows-") {
        (format!("modlist-{target}.zip"), "modlist.exe")
    } else {
        (format!("modlist-{target}.tar.gz"), "modlist")
    }
}

pub fn find_checksum(sums: &str, archive: &str) -> Result<String> {
    for line in sums.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((hash, rest)) = line.split_once(char::is_whitespace) else { continue };
        let name = rest.trim_start();
        let name = name.strip_prefix('*').unwrap_or(name);
        let name = name.strip_prefix("./").unwrap_or(name);
        if name == archive {
            if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                bail!("SHA256SUMS has an invalid checksum for {archive}.");
            }
            return Ok(hash.to_ascii_lowercase());
        }
    }
    bail!("SHA256SUMS does not list {archive}.")
}

pub fn download_client(repo: &Url, timeout: Option<Duration>) -> Result<Client> {
    let require_https = repo.scheme() == "https";
    let policy = redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= 10 {
            attempt.error("Too many redirects")
        } else if require_https && attempt.url().scheme() != "https" {
            attempt.error("Refusing insecure HTTP redirect")
        } else {
            attempt.follow()
        }
    });
    let builder = Client::builder().user_agent(USER_AGENT).connect_timeout(Duration::from_secs(10)).redirect(policy);
    let builder = match timeout {
        Some(t) => builder.timeout(t),
        None => builder.timeout(None),
    };
    builder.build().map_err(Into::into)
}

fn send_get(client: &Client, url: &Url, refused_verb: &str) -> Result<Response> {
    let host = url.host_str().unwrap_or("the download server").to_string();
    let response = client.get(url.clone()).send().map_err(|e| anyhow!("Cannot reach {host}: {}", root_cause(&e)))?;
    if !response.status().is_success() {
        bail!("{host} refused {refused_verb} (HTTP {})", response.status().as_u16());
    }
    Ok(response)
}

pub fn fetch_text(client: &Client, url: &Url) -> Result<String> {
    send_get(client, url, "the request")?.text().context("Cannot read the response")
}

pub fn download_and_hash(client: &Client, url: &Url, dest: &Path) -> Result<String> {
    let mut response = send_get(client, url, "the download")?;
    let expected = response.content_length();
    let mut file = fs::File::create(dest).with_context(|| format!("Cannot create {}", dest.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    let mut received = 0u64;
    loop {
        let n = response.read(&mut buffer).context("The download was interrupted")?;
        if n == 0 {
            break;
        }
        file.write_all(&buffer[..n]).context("Cannot write the download")?;
        hasher.update(&buffer[..n]);
        received += n as u64;
    }
    if expected.is_some_and(|len| len != received) {
        bail!("The download was interrupted");
    }
    file.flush().context("Cannot write the download")?;
    Ok(hex_lower(&hasher.finalize()))
}

fn hex_lower(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

pub fn extract_binary(archive_path: &Path, archive_name: &str, binary_name: &str, dest: &Path) -> Result<()> {
    if archive_name.ends_with(".zip") {
        extract_zip(archive_path, binary_name, dest)
    } else if archive_name.ends_with(".tar.gz") {
        extract_tar_gz(archive_path, binary_name, dest)
    } else {
        bail!("Unsupported archive format: {archive_name}")
    }
}

fn matches_entry_name(name: &str, binary_name: &str) -> bool {
    let normalized = name.replace('\\', "/");
    let trimmed = normalized.strip_prefix("./").unwrap_or(&normalized);
    trimmed == binary_name
}

fn write_extracted(reader: &mut impl Read, dest: &Path) -> Result<()> {
    let mut out = fs::File::create(dest).with_context(|| format!("Cannot create {}", dest.display()))?;
    io::copy(reader, &mut out).context("Cannot unpack release archive")?;
    out.flush().context("Cannot unpack release archive")?;
    Ok(())
}

fn extract_tar_gz(archive_path: &Path, binary_name: &str, dest: &Path) -> Result<()> {
    let file = fs::File::open(archive_path).with_context(|| format!("Cannot open {}", archive_path.display()))?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
    for entry in archive.entries().context("Cannot read release archive")? {
        let mut entry = entry.context("Cannot read release archive")?;
        let path = entry.path().context("Invalid path in release archive")?;
        if matches_entry_name(&path.to_string_lossy(), binary_name) {
            if !entry.header().entry_type().is_file() {
                bail!("Expected {binary_name} in the archive to be a regular file.");
            }
            return write_extracted(&mut entry, dest);
        }
    }
    bail!("The archive does not contain {binary_name}.")
}

fn extract_zip(archive_path: &Path, binary_name: &str, dest: &Path) -> Result<()> {
    let file = fs::File::open(archive_path).with_context(|| format!("Cannot open {}", archive_path.display()))?;
    let mut archive = zip::ZipArchive::new(file).context("Cannot read release archive")?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).context("Cannot read release archive")?;
        let name = entry.name().context("Invalid path in release archive")?;
        if matches_entry_name(&name, binary_name) {
            if !entry.is_file() {
                bail!("Expected {binary_name} in the archive to be a regular file.");
            }
            return write_extracted(&mut entry, dest);
        }
    }
    bail!("The archive does not contain {binary_name}.")
}

fn root_cause(error: &reqwest::Error) -> String {
    let mut source: &dyn std::error::Error = error;
    while let Some(next) = source.source() {
        source = next;
    }
    source.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    #[test]
    fn semver_ordering_and_validation() {
        let order = ["0.2.0", "0.2.1", "0.3.0-alpha.1", "0.3.0-alpha.2", "0.3.0-alpha.beta", "0.3.0-beta.1", "0.3.0"];
        for pair in order.windows(2) {
            assert!(is_newer(pair[0], pair[1]), "{} should be < {}", pair[0], pair[1]);
            assert!(!is_newer(pair[1], pair[0]), "{} should not be < {}", pair[1], pair[0]);
        }
        assert!(is_newer("v0.2.0", "V0.3.0+build.1"));
        assert!(!is_newer("0.2.0", "0.2.0+build.9"));
        assert_eq!(normalize_version("v0.3.0").unwrap(), "0.3.0");
        assert_eq!(normalize_version("0.3.0-rc.1+abc").unwrap(), "0.3.0-rc.1+abc");

        for bad in ["", "0.2", "1.2.3.4", "vv0.3.0", "../x", "01.2.3", "0.3.0-", "0.3.0-a..b", "0.3.0+"] {
            assert!(normalize_version(bad).is_err(), "{bad} should be rejected");
        }
    }

    #[test]
    fn update_state_check_and_notify_windows() {
        let fresh = UpdateState::default();
        assert!(fresh.should_check(1_000));
        assert_eq!(fresh.should_notify("0.2.0", 1_000), None);

        let notified = UpdateState {
            checked_at: Some(1_000),
            latest: Some("0.3.0".into()),
            notified_at: Some(1_000),
            notified_version: Some("0.3.0".into()),
        };
        assert!(!notified.should_check(1_000 + CHECK_INTERVAL - 1));
        assert_eq!(notified.should_notify("0.2.0", 1_000 + NOTIFY_INTERVAL - 1), None);

        assert!(notified.should_check(1_000 + CHECK_INTERVAL));
        assert_eq!(notified.should_notify("0.2.0", 1_000 + NOTIFY_INTERVAL), Some("0.3.0"));

        let newer_discovered = UpdateState { latest: Some("0.3.1".into()), ..notified.clone() };
        assert_eq!(newer_discovered.should_notify("0.2.0", 1_000 + 60), Some("0.3.1"));

        assert_eq!(notified.should_notify("0.3.0", 1_000 + NOTIFY_INTERVAL), None);
        assert_eq!(notified.should_notify("0.4.0", 1_000 + NOTIFY_INTERVAL), None);
    }

    #[test]
    fn state_round_trip_and_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/update.toml");
        assert_eq!(load_state_at(&path), UpdateState::default());

        let state = UpdateState {
            checked_at: Some(42),
            latest: Some("0.3.0".into()),
            notified_at: Some(42),
            notified_version: Some("0.3.0".into()),
        };
        save_state_at(&path, &state).unwrap();
        assert_eq!(load_state_at(&path), state);

        fs::write(&path, "not valid = [toml").unwrap();
        assert_eq!(load_state_at(&path), UpdateState::default());
    }

    #[test]
    fn checksum_parsing() {
        let digest = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let sums = format!(
            "{digest}  modlist-x86_64-unknown-linux-musl.tar.gz\n{} *modlist-x86_64-pc-windows-msvc.zip\n",
            digest.to_ascii_uppercase()
        );
        assert_eq!(find_checksum(&sums, "modlist-x86_64-unknown-linux-musl.tar.gz").unwrap(), digest);
        assert_eq!(find_checksum(&sums, "modlist-x86_64-pc-windows-msvc.zip").unwrap(), digest);
        assert!(find_checksum(&sums, "missing.tar.gz").is_err());
        assert!(
            find_checksum(
                "badhash  modlist-x86_64-unknown-linux-musl.tar.gz\n",
                "modlist-x86_64-unknown-linux-musl.tar.gz"
            )
            .is_err()
        );
    }

    #[test]
    fn extracts_from_tar_gz_and_zip() {
        let dir = tempfile::tempdir().unwrap();

        let tar_path = dir.path().join("release.tar.gz");
        {
            let file = fs::File::create(&tar_path).unwrap();
            let gz = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
            let mut builder = tar::Builder::new(gz);
            let mut other = tar::Header::new_gnu();
            other.set_size(2);
            other.set_mode(0o644);
            other.set_cksum();
            builder.append_data(&mut other, "README.md", b"hi".as_slice()).unwrap();

            let mut bin = tar::Header::new_gnu();
            bin.set_size(6);
            bin.set_mode(0o755);
            bin.set_cksum();
            builder.append_data(&mut bin, "modlist", b"binary".as_slice()).unwrap();
            builder.into_inner().unwrap().finish().unwrap();
        }
        let extracted = dir.path().join("out-unix");
        extract_binary(&tar_path, "modlist-x86_64-unknown-linux-musl.tar.gz", "modlist", &extracted).unwrap();
        assert_eq!(fs::read(&extracted).unwrap(), b"binary");
        assert!(extract_binary(&tar_path, "modlist-x86_64-unknown-linux-musl.tar.gz", "missing", &extracted).is_err());

        let symlink_tar = dir.path().join("symlink.tar.gz");
        {
            let file = fs::File::create(&symlink_tar).unwrap();
            let gz = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
            let mut builder = tar::Builder::new(gz);
            let mut link = tar::Header::new_gnu();
            link.set_entry_type(tar::EntryType::Symlink);
            link.set_size(0);
            link.set_cksum();
            builder.append_link(&mut link, "modlist", "/etc/passwd").unwrap();
            builder.into_inner().unwrap().finish().unwrap();
        }
        assert!(extract_binary(&symlink_tar, "a.tar.gz", "modlist", &extracted).is_err());

        let zip_path = dir.path().join("release.zip");
        {
            let file = fs::File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            writer.start_file("README.md", opts).unwrap();
            writer.write_all(b"readme").unwrap();
            writer.start_file("modlist.exe", opts).unwrap();
            writer.write_all(b"winbin").unwrap();
            writer.finish().unwrap();
        }
        let extracted_win = dir.path().join("out-win.exe");
        extract_binary(&zip_path, "modlist-x86_64-pc-windows-msvc.zip", "modlist.exe", &extracted_win).unwrap();
        assert_eq!(fs::read(&extracted_win).unwrap(), b"winbin");
        assert!(
            extract_binary(&zip_path, "modlist-x86_64-pc-windows-msvc.zip", "missing.exe", &extracted_win).is_err()
        );
    }

    #[test]
    fn latest_release_redirect_handling() {
        fn serve_once(status: u16, location: Option<&str>) -> Url {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
            let loc = location.map(str::to_string);
            std::thread::spawn(move || {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut line = String::new();
                    let _ = reader.read_line(&mut line);
                    let mut reply = format!("HTTP/1.1 {status} X\r\nContent-Length: 0\r\nConnection: close\r\n");
                    if let Some(l) = loc {
                        reply.push_str(&format!("Location: {l}\r\n"));
                    }
                    reply.push_str("\r\n");
                    let _ = stream.write_all(reply.as_bytes());
                }
            });
            url
        }

        let u1 = serve_once(302, Some("/releases/tag/v0.9.0"));
        assert_eq!(
            fetch_latest_version(&u1, Duration::from_secs(2), Duration::from_secs(2)).unwrap().as_deref(),
            Some("0.9.0")
        );

        let u2 = serve_once(302, Some("http://127.0.0.1/modlist-org/modlist-org-cli/releases/tag/v1.2.3/"));
        assert_eq!(
            fetch_latest_version(&u2, Duration::from_secs(2), Duration::from_secs(2)).unwrap().as_deref(),
            Some("1.2.3")
        );

        let u3 = serve_once(302, Some("/modlist-org/modlist-org-cli/releases"));
        assert_eq!(fetch_latest_version(&u3, Duration::from_secs(2), Duration::from_secs(2)).unwrap(), None);

        let u4 = serve_once(500, None);
        assert!(fetch_latest_version(&u4, Duration::from_secs(2), Duration::from_secs(2)).is_err());
    }

    #[test]
    fn cargo_install_detection_and_hints() {
        let dir = tempfile::tempdir().unwrap();
        let cargo_bin = dir.path().join("bin");
        let other_bin = dir.path().join("other");
        fs::create_dir_all(&cargo_bin).unwrap();
        fs::create_dir_all(&other_bin).unwrap();

        let in_cargo = cargo_bin.join("modlist");
        let outside = other_bin.join("modlist");
        fs::write(&in_cargo, b"").unwrap();
        fs::write(&outside, b"").unwrap();

        assert!(is_in_dir(&in_cargo, &cargo_bin));
        assert!(!is_in_dir(&outside, &cargo_bin));
        assert!(!is_in_dir(&in_cargo, &dir.path().join("missing")));

        assert_eq!(cargo_install_command(None), "cargo install modlist");
        assert_eq!(cargo_install_command(Some("0.3.0")), "cargo install modlist --version 0.3.0");

        let url = Url::parse("https://github.com/modlist-org/modlist-org-cli/releases/tag/v0.3.0").unwrap();
        let notice = format_notice_with_command("0.2.0", "0.3.0", &url, &cargo_install_command(None));
        assert!(notice.contains("cargo install modlist"), "{notice}");
    }
}
