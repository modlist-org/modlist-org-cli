//! Where requests go, which token they carry, and which mod the current project is.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use reqwest::Url;
use serde::Deserialize;

const DEFAULT_HOST: &str = "https://modlist.org";
pub const DEFAULT_REPO_URL: &str = "https://github.com/modlist-org/modlist-org-cli";
const PROJECT_FILE: &str = ".modlist.toml";

pub fn host() -> Result<Url> {
    let raw = std::env::var("MODLIST_HOST").unwrap_or_default();
    parse_url("MODLIST_HOST", if raw.is_empty() { DEFAULT_HOST } else { &raw })
}

pub fn update_repo_url() -> Result<Url> {
    let raw = std::env::var("MODLIST_UPDATE_URL").unwrap_or_default();
    parse_update_url(&raw)
}

fn parse_update_url(raw: &str) -> Result<Url> {
    let trimmed = raw.trim();
    let target = if trimmed.is_empty() { DEFAULT_REPO_URL } else { trimmed.trim_end_matches('/') };
    parse_url("MODLIST_UPDATE_URL", target)
}

fn parse_url(var: &str, raw: &str) -> Result<Url> {
    let url = Url::parse(raw).with_context(|| format!("{var} is not a URL: {raw}"))?;
    // Tokens and self-updates only go over TLS, so plain HTTP is for local servers only
    let is_local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    if url.scheme() != "https" && !(url.scheme() == "http" && is_local) {
        bail!("{var} must use https (http is only allowed for localhost): {raw}");
    }
    Ok(url)
}

pub fn env_token() -> Option<String> {
    std::env::var("MODLIST_TOKEN").ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

/// MODLIST_TOKEN, or else the token `auth login` saved for this host.
pub fn token(host: &Url) -> Option<String> {
    env_token().or_else(|| saved_tokens().ok()?.remove(&host_key(host)))
}

/// Save a host's token, or forget it with `None`. Returns whether one was saved before.
pub fn save_token(host: &Url, token: Option<&str>) -> Result<bool> {
    let path = tokens_path()?;
    let mut tokens = saved_tokens()?;
    let had = match token {
        Some(token) => tokens.insert(host_key(host), token.to_string()).is_some(),
        None => tokens.remove(&host_key(host)).is_some(),
    };
    let dir = path.parent().context("Invalid config directory")?;
    std::fs::create_dir_all(dir).with_context(|| format!("Cannot create {}", dir.display()))?;
    // A temporary file is private (0600 on Unix), so the token is never readable by others, not even halfway
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    std::io::Write::write_all(&mut file, toml::to_string(&tokens)?.as_bytes())?;
    file.persist(&path).with_context(|| format!("Cannot write {}", path.display()))?;
    Ok(had)
}

/// Tokens by host, so a token only ever goes back to the server that gave it.
fn saved_tokens() -> Result<BTreeMap<String, String>> {
    let path = tokens_path()?;
    match std::fs::read_to_string(&path) {
        Ok(text) => toml::from_str(&text).with_context(|| format!("Invalid {}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(e).with_context(|| format!("Cannot read {}", path.display())),
    }
}

fn host_key(host: &Url) -> String {
    host.origin().ascii_serialization()
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

pub fn tokens_path() -> Result<PathBuf> {
    let base = if cfg!(windows) {
        env_path("APPDATA")
    } else {
        env_path("XDG_CONFIG_HOME").or_else(|| env_path("HOME").map(|home| home.join(".config")))
    };
    Ok(base.context("Cannot find a config directory (set HOME)")?.join("modlist").join("tokens.toml"))
}

pub fn cache_dir() -> Result<PathBuf> {
    let base = if cfg!(windows) {
        env_path("LOCALAPPDATA").or_else(|| env_path("APPDATA"))
    } else {
        env_path("XDG_CACHE_HOME").or_else(|| env_path("HOME").map(|home| home.join(".cache")))
    };
    Ok(base.context("Cannot find a cache directory (set HOME)")?.join("modlist"))
}

/// `.modlist.toml`, kept beside a mod's source.
#[derive(Deserialize, Default, Debug, PartialEq)]
pub struct Project {
    /// Slug of the mod this project builds
    #[serde(rename = "mod")]
    pub slug: Option<String>,
    pub branch: Option<String>,
}

/// The project file in the current directory or the nearest one above it.
pub fn project() -> Result<Project> {
    let cwd = std::env::current_dir().context("Cannot read the current directory")?;
    match find_up(&cwd) {
        Some(path) => read_project(&path),
        None => Ok(Project::default()),
    }
}

fn find_up(from: &Path) -> Option<PathBuf> {
    from.ancestors().map(|dir| dir.join(PROJECT_FILE)).find(|path| path.is_file())
}

fn read_project(path: &Path) -> Result<Project> {
    let text = std::fs::read_to_string(path).with_context(|| format!("Cannot read {}", path.display()))?;
    toml::from_str(&text).with_context(|| format!("Invalid {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts() {
        assert!(parse_url("MODLIST_HOST", "https://modlist.org").is_ok());
        assert!(parse_url("MODLIST_HOST", "http://localhost:3000").is_ok());
        assert!(parse_url("MODLIST_HOST", "http://127.0.0.1:8080").is_ok());
        assert!(parse_url("MODLIST_HOST", "http://modlist.org").is_err());
        assert!(parse_url("MODLIST_HOST", "http://localhost.example.com").is_err());
        assert!(parse_url("MODLIST_HOST", "modlist.org").is_err());
    }

    #[test]
    fn update_repo_urls() {
        assert_eq!(parse_update_url("").unwrap().as_str(), DEFAULT_REPO_URL);
        assert_eq!(parse_update_url("  ").unwrap().as_str(), DEFAULT_REPO_URL);
        assert_eq!(
            parse_update_url("https://github.com/modlist-org/modlist-org-cli/").unwrap().as_str(),
            DEFAULT_REPO_URL
        );
        assert_eq!(parse_update_url("http://127.0.0.1:8080/").unwrap().as_str(), "http://127.0.0.1:8080/");
        assert!(parse_update_url("http://example.com").is_err());
        assert!(parse_update_url("not a url").is_err());
    }

    #[test]
    fn project_is_found_above() {
        let root = tempfile::tempdir().unwrap();
        let nested = root.path().join("src/deep");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(root.path().join(PROJECT_FILE), "mod = \"overlayer\"\nbranch = \"beta\"\n").unwrap();
        let project = read_project(&find_up(&nested).unwrap()).unwrap();
        assert_eq!(project, Project { slug: Some("overlayer".into()), branch: Some("beta".into()) });
    }
}
