//! The modlist.org HTTP API.

use std::collections::HashSet;
use std::fmt;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use reqwest::blocking::{Client, RequestBuilder, Response};
use reqwest::{Method, StatusCode, Url, header, redirect};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::config;
use crate::model::{ModDetail, ModPage, OrgDetail, OrgList, User};

// The server guesses an OS from the user agent, so ours names none
const USER_AGENT: &str = concat!("modlist-cli/", env!("CARGO_PKG_VERSION"));
pub const PAGE_SIZE: usize = 100;
pub const MAX_MOD_LIMIT: usize = 1000;
const MAX_PAGES: usize = 20;

/// A response the API refused with.
#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub message: String,
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.status {
            StatusCode::UNAUTHORIZED => {
                f.write_str("This needs a login. Run `modlist auth login` or set MODLIST_TOKEN.")
            }
            StatusCode::TOO_MANY_REQUESTS if self.message.is_empty() => {
                f.write_str("Too many requests. Wait a moment and try again, or use a smaller --limit.")
            }
            _ if self.message.is_empty() => write!(f, "HTTP {}", self.status),
            _ => write!(f, "{} (HTTP {})", self.message, self.status.as_u16()),
        }
    }
}

impl std::error::Error for ApiError {}

pub struct Api {
    client: Client,
    host: Url,
    token: Option<String>,
}

#[derive(Default)]
pub struct ModQuery {
    pub search: Option<String>,
    pub games: Vec<String>,
    pub categories: Vec<String>,
    pub sort: &'static str,
    pub limit: usize,
    pub page: usize,
}

impl Api {
    pub fn new() -> Result<Self> {
        let client = Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            // Servers drop idle connections; `auth login` polls every 5 seconds, so never reuse one that old
            .pool_idle_timeout(Duration::from_secs(2))
            // The only redirect is a download's, and its target must not be fetched with our token
            .redirect(redirect::Policy::none())
            .build()?;
        let host = config::host()?;
        Ok(Self { client, token: config::token(&host), host })
    }

    pub fn host(&self) -> &Url {
        &self.host
    }

    pub fn has_token(&self) -> bool {
        self.token.is_some()
    }

    pub fn with_token(self, token: String) -> Self {
        Self { token: Some(token), ..self }
    }

    /// A page of the site, such as `["mods", slug]`.
    pub fn site_url(&self, segments: &[&str]) -> Url {
        let mut url = self.host.clone();
        url.set_query(None);
        if let Ok(mut path) = url.path_segments_mut() {
            path.clear().extend(segments);
        }
        url
    }

    fn api_url(&self, segments: &[&str]) -> Url {
        self.site_url(&[&["api"], segments].concat())
    }

    /// Resolve what the user typed after `modlist api`; never leaves the host's `/api/`.
    pub fn raw_url(&self, endpoint: &str) -> Result<Url> {
        let path = endpoint.trim_start_matches('/');
        let path = path.strip_prefix("api/").unwrap_or(path);
        let root = self.site_url(&["api", ""]);
        let url = root.join(&format!("./{path}")).with_context(|| format!("Invalid endpoint: {endpoint}"))?;
        if url.origin() != root.origin() || !url.path().starts_with(root.path()) {
            bail!("Endpoint must stay under {root}: {endpoint}");
        }
        Ok(url)
    }

    pub fn request(&self, method: Method, url: Url) -> RequestBuilder {
        let request = self.client.request(method, url).header(header::ACCEPT, "application/json");
        match &self.token {
            Some(token) => request.bearer_auth(token),
            None => request,
        }
    }

    pub fn send(&self, request: RequestBuilder) -> Result<Response> {
        request
            .send()
            .map_err(|e| anyhow!("Cannot reach {}: {}", self.host.host_str().unwrap_or("the server"), root_cause(&e)))
    }

    fn get<T: DeserializeOwned>(&self, url: Url) -> Result<T> {
        let response = check(self.send(self.request(Method::GET, url))?)?;
        let body = response.text().context("Cannot read the response")?;
        serde_json::from_str(&body).context("The server sent something unexpected")
    }

    fn mods_page_url(&self, query: &ModQuery, size: usize, page: usize) -> Url {
        let mut url = self.api_url(&["mods"]);
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("sortBy", query.sort);
            pairs.append_pair("limit", &size.to_string());
            pairs.append_pair("page", &page.to_string());
            if let Some(search) = &query.search {
                pairs.append_pair("search", search);
            }
            if !query.games.is_empty() {
                pairs.append_pair("game", &query.games.join(","));
            }
            if !query.categories.is_empty() {
                pairs.append_pair("categories", &query.categories.join(","));
            }
        }
        url
    }

    /// Mods matching the query, and how many there are in total.
    pub fn mods(&self, query: &ModQuery) -> Result<ModPage> {
        let start_page = query.page.max(1);
        let limit = query.limit.clamp(1, MAX_MOD_LIMIT);
        if start_page > 1 {
            if limit > PAGE_SIZE {
                bail!("--page can only be used with --limit up to {PAGE_SIZE}.");
            }
            let mut page: ModPage = self.get(self.mods_page_url(query, limit, start_page))?;
            page.mods.truncate(limit);
            return Ok(page);
        }

        // Pages keep one size, or their offsets would not line up
        let size = limit.min(PAGE_SIZE);
        let mut result = ModPage::default();
        let mut seen = HashSet::new();
        for page in 1..=MAX_PAGES {
            let next: ModPage = self.get(self.mods_page_url(query, size, page))?;
            let received = next.mods.len();
            let mut added = 0;
            for item in next.mods {
                let key = if item.id.is_empty() { item.slug.clone() } else { item.id.clone() };
                if key.is_empty() || seen.insert(key) {
                    result.mods.push(item);
                    added += 1;
                }
            }
            result.pagination = next.pagination;
            if received == 0
                || added == 0
                || result.mods.len() >= limit
                || (result.pagination.total > 0 && result.mods.len() >= result.pagination.total)
                || (result.pagination.total_pages > 0 && page >= result.pagination.total_pages)
                || (result.pagination.total == 0 && result.pagination.total_pages == 0 && received < size)
            {
                break;
            }
        }
        result.mods.truncate(limit);
        Ok(result)
    }

    /// Send JSON to `/api/{segments}` with POST.
    pub fn post(&self, segments: &[&str], body: &Value) -> Result<Value> {
        let response = check(self.send(self.request(Method::POST, self.api_url(segments)).json(body))?)?;
        response.json().context("The server sent something unexpected")
    }

    /// Send JSON to `/api/{segments}` with PUT.
    pub fn put(&self, segments: &[&str], body: &Value) -> Result<Value> {
        let response = check(self.send(self.request(Method::PUT, self.api_url(segments)).json(body))?)?;
        response.json().context("The server sent something unexpected")
    }

    /// Send DELETE to `/api/{segments}`.
    pub fn delete(&self, segments: &[&str]) -> Result<Value> {
        let response = check(self.send(self.request(Method::DELETE, self.api_url(segments)))?)?;
        response.json().context("The server sent something unexpected")
    }

    /// The same, with a refusal returned as it is: the device login reads its own error codes.
    pub fn post_unchecked(&self, segments: &[&str], body: &Value) -> Result<Value> {
        let response = self.send(self.request(Method::POST, self.api_url(segments)).json(body))?;
        response.json().context("The server sent something unexpected")
    }

    /// The user the token belongs to.
    pub fn me(&self) -> Result<User> {
        #[derive(serde::Deserialize)]
        struct Me {
            user: Option<User>,
        }
        let me: Me = self.get(self.api_url(&["auth", "me"]))?;
        me.user.ok_or_else(|| ApiError { status: StatusCode::UNAUTHORIZED, message: String::new() }.into())
    }

    pub fn mod_detail(&self, slug: &str) -> Result<ModDetail> {
        self.get(self.api_url(&["mods", slug]))
            .map_err(|e| not_found(e, "The requested mod could not be found or has not been approved yet."))
    }

    pub fn orgs(&self) -> Result<OrgList> {
        self.get(self.api_url(&["orgs"]))
    }

    pub fn org_detail(&self, slug: &str) -> Result<OrgDetail> {
        self.get(self.api_url(&["orgs", slug])).map_err(|e| not_found(e, "Organization not found."))
    }

    /// Where a version's file is hosted. The server counts every call as a download, so call once.
    pub fn download_location(&self, slug: &str, version: &str, branch_id: &str, file: usize) -> Result<Url> {
        let mut url = self.api_url(&["mods", slug, "download"]);
        url.query_pairs_mut()
            .append_pair("version", version)
            .append_pair("branch", branch_id)
            .append_pair("file", &file.to_string());
        let response = check(self.send(self.request(Method::GET, url))?)?;
        let location = response
            .headers()
            .get(header::LOCATION)
            .and_then(|value| std::str::from_utf8(value.as_bytes()).ok())
            .context("The server did not say where the file is")?;
        let location = response.url().join(location).context("The server sent an invalid download link")?;
        if !matches!(location.scheme(), "http" | "https") {
            bail!("The server sent an invalid download link");
        }
        Ok(location)
    }

    /// Fetch a file from wherever it is hosted, without our token.
    pub fn fetch_file(&self, url: &Url) -> Result<Response> {
        let client =
            Client::builder().user_agent(USER_AGENT).connect_timeout(Duration::from_secs(10)).timeout(None).build()?;
        let host = url.host_str().unwrap_or("the file host").to_string();
        let response =
            client.get(url.clone()).send().map_err(|e| anyhow!("Cannot reach {host}: {}", root_cause(&e)))?;
        if !response.status().is_success() {
            bail!("{host} refused the download (HTTP {})", response.status().as_u16());
        }
        Ok(response)
    }
}

/// Pass successes and redirects through; turn the rest into the server's own message.
fn check(response: Response) -> Result<Response> {
    let status = response.status();
    if status.is_success() || status.is_redirection() {
        return Ok(response);
    }
    let body: Value = response.json().unwrap_or_default();
    Err(ApiError { status, message: error_message(&body) }.into())
}

pub fn error_message(body: &Value) -> String {
    let message = ["statusMessage", "message"].iter().find_map(|key| body[key].as_str().filter(|m| !m.is_empty()));
    crate::style::clean_line(message.unwrap_or_default())
}

fn not_found(error: anyhow::Error, message: &'static str) -> anyhow::Error {
    match error.downcast_ref::<ApiError>() {
        Some(e) if e.status == StatusCode::NOT_FOUND => anyhow!(message),
        _ => error,
    }
}

// reqwest's own message repeats the URL; the innermost cause is the useful part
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

    fn api() -> Api {
        Api { client: Client::new(), host: Url::parse("https://modlist.org").unwrap(), token: None }
    }

    #[test]
    fn raw_urls_stay_under_the_api() {
        let api = api();
        for endpoint in ["mods/quartz", "/mods/quartz", "api/mods/quartz", "/api/mods/quartz"] {
            assert_eq!(api.raw_url(endpoint).unwrap().as_str(), "https://modlist.org/api/mods/quartz");
        }
        assert_eq!(api.raw_url("mods?limit=1").unwrap().query(), Some("limit=1"));
        for endpoint in
            ["../admin", "mods/../../x", "..%2f/../../x", "//evil.example/api/x", "https://evil.example/api/"]
        {
            let url = api.raw_url(endpoint);
            assert!(
                url.as_ref().map_or(true, |u| u.host_str() == Some("modlist.org") && u.path().starts_with("/api/")),
                "{endpoint} -> {url:?}"
            );
        }
        assert!(api.raw_url("../admin").is_err());
    }

    #[test]
    fn slugs_are_escaped() {
        assert_eq!(api().api_url(&["mods", "a/../b?c"]).path(), "/api/mods/a%2F..%2Fb%3Fc");
    }
}
