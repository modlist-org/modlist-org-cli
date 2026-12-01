use anyhow::{Context, Result};
use reqwest::Url;

use crate::api::Api;
use crate::cli::BrowseArgs;
use crate::config;
use crate::output::{is_terminal, note, print};
use crate::target::Target;

pub fn browse(api: &Api, args: &BrowseArgs) -> Result<()> {
    let has_mod = args.target.is_some() || config::project()?.slug.is_some();
    let url = if has_mod {
        api.site_url(&["mods", &Target::resolve(args.target.as_deref())?.slug])
    } else {
        api.site_url(&[])
    };
    if args.no_browser { print(&format!("{url}\n")) } else { open(&url) }
}

pub fn open(url: &Url) -> Result<()> {
    if is_terminal() {
        note(&format!("Opening {url}"));
    }
    open::that_detached(url.as_str()).with_context(|| format!("Cannot open a browser for {url}"))
}
