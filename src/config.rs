//! Where requests go, which token they carry, and which mod the current project is.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use reqwest::Url;
use serde::Deserialize;

const DEFAULT_HOST: &str = "https://modlist.org";
const PROJECT_FILE: &str = ".modlist.toml";

pub fn host() -> Result<Url> {
    let raw = std::env::var("MODLIST_HOST").unwrap_or_default();
    parse_host(if raw.is_empty() { DEFAULT_HOST } else { &raw })
}

fn parse_host(raw: &str) -> Result<Url> {
    let url = Url::parse(raw).with_context(|| format!("MODLIST_HOST is not a URL: {raw}"))?;
    // The token travels with every request, so plain HTTP is for local servers only
    let is_local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    if url.scheme() != "https" && !(url.scheme() == "http" && is_local) {
        bail!("MODLIST_HOST must use https (http is only allowed for localhost): {raw}");
    }
    Ok(url)
}

pub fn token() -> Option<String> {
    std::env::var("MODLIST_TOKEN").ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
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
        assert!(parse_host("https://modlist.org").is_ok());
        assert!(parse_host("http://localhost:3000").is_ok());
        assert!(parse_host("http://127.0.0.1:8080").is_ok());
        assert!(parse_host("http://modlist.org").is_err());
        assert!(parse_host("http://localhost.example.com").is_err());
        assert!(parse_host("modlist.org").is_err());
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
