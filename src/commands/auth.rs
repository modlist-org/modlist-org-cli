//! Login by OAuth device code: the CLI shows a code, the person approves it on the site.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use reqwest::{StatusCode, Url};
use serde_json::json;

use crate::api::{Api, ApiError, error_message};
use crate::commands::browse;
use crate::config;
use crate::output::{is_terminal, note, print};
use crate::style::{Tone, bold, bold_tone, clean_line};

pub fn login(api: &Api) -> Result<()> {
    let start = api.post(&["auth", "device", "code"], &json!({}))?;
    let field = |key: &str| start[key].as_str().map(str::to_string).context("The server sent something unexpected");
    let (device_code, user_code, page) = (field("device_code")?, field("user_code")?, field("verification_uri")?);
    let mut interval = start["interval"].as_u64().unwrap_or(5).max(1);

    note(&format!("Your one-time code: {}", bold(&clean_line(&user_code))));
    note(&format!("Approve it at {}", clean_line(&page)));
    // Only ever open a page of the server we log in to
    let complete = start["verification_uri_complete"].as_str().and_then(|u| Url::parse(u).ok());
    if let Some(url) = complete.filter(|u| u.origin() == api.host().origin())
        && is_terminal()
    {
        // No browser (SSH) is fine: the address above works on any device
        let _ = browse::open(&url);
    }

    // The server ends the wait: the code expires after 15 minutes
    let token = loop {
        std::thread::sleep(Duration::from_secs(interval));
        let reply = api.post_unchecked(&["auth", "device", "token"], &json!({ "device_code": device_code }))?;
        if let Some(token) = reply["access_token"].as_str() {
            break token.to_string();
        }
        match reply["error"].as_str() {
            Some("authorization_pending") => {}
            Some("slow_down") => interval += 5,
            Some("access_denied") => bail!("The login was denied."),
            Some("expired_token") => bail!("The code expired. Run `modlist auth login` again."),
            other => bail!("The login failed: {}", other.map_or_else(|| error_message(&reply), clean_line)),
        }
    };

    config::save_token(api.host(), Some(&token))?;
    let user = Api::new()?.with_token(token).me()?;
    note(&format!(
        "{} Logged in to {} as {}",
        bold_tone(Tone::Success, "✓"),
        host_name(api),
        bold(&clean_line(user.display_name()))
    ));
    if config::env_token().is_some() {
        note("MODLIST_TOKEN is set, so commands use it instead of this login.");
    }
    Ok(())
}

pub fn logout(api: &Api) -> Result<()> {
    if config::save_token(api.host(), None)? {
        note(&format!("Logged out of {}", host_name(api)));
    } else {
        note(&format!("Not logged in to {}", host_name(api)));
    }
    if config::env_token().is_some() {
        note("MODLIST_TOKEN is still set.");
    }
    Ok(())
}

pub fn status(api: &Api) -> Result<()> {
    if !api.has_token() {
        return Err(login_needed());
    }
    let user = api.me()?;
    let source = if config::env_token().is_some() {
        "MODLIST_TOKEN".into()
    } else {
        config::tokens_path()?.display().to_string()
    };
    print(&format!(
        "Logged in to {} as {} (@{})\nToken: {source}\n",
        host_name(api),
        clean_line(user.display_name()),
        clean_line(&user.username)
    ))
}

pub fn token(api: &Api) -> Result<()> {
    let token = config::token(api.host()).ok_or_else(login_needed)?;
    print(&format!("{token}\n"))
}

fn login_needed() -> anyhow::Error {
    ApiError { status: StatusCode::UNAUTHORIZED, message: String::new() }.into()
}

fn host_name(api: &Api) -> String {
    api.host().host_str().unwrap_or_default().to_string()
}
