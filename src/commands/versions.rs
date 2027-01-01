use std::path::Path;

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value};

use crate::api::Api;
use crate::cli::{ReleaseArgs, VersionCreateArgs, VersionListArgs, VersionViewArgs};
use crate::commands::api::read_input;
use crate::commands::mods::{date, numbered};
use crate::files;
use crate::labels::{LOADERS, PLATFORMS};
use crate::markdown;
use crate::model::{Mod, VERSION_FIELDS, Version};
use crate::output::{is_terminal, note, print, print_json, tsv};
use crate::style::{Tone, accent, bold, bold_tone, clean, clean_line, edges, hairline, muted, tone};
use crate::target::Target;

pub fn list(api: &Api, args: &VersionListArgs) -> Result<()> {
    args.json.check(VERSION_FIELDS)?;
    let target = Target::resolve(args.target.as_deref())?;
    let item = api.mod_detail(&target.slug)?.item;
    // A list shows every branch unless one is asked for here; the project's branch is for publishing
    let branch = Target { branch: None, ..target }.branch_id(&item, &args.branch)?;
    let versions: Vec<&Version> = match branch {
        Some(id) => item.branch_versions(id).into_iter().take(args.limit).collect(),
        None => item.versions.iter().take(args.limit).collect(),
    };

    if args.json.wanted() {
        let values = versions.iter().map(|v| item.version_json(v)).collect();
        return print_json(&args.json, VERSION_FIELDS, Value::Array(values));
    }
    if !is_terminal() {
        let line =
            |v: &&Version| tsv(&[&v.version, item.branch_name(v), state(v).map_or("", |(_, s)| s), &v.created_at]);
        return print(&versions.iter().map(line).collect::<String>());
    }
    if versions.is_empty() {
        note("No versions yet.");
        return Ok(());
    }
    let rule = hairline();
    let mut out = format!("{}\n{rule}\n", bold(&clean_line(&item.name)));
    for version in versions {
        out.push_str(&format!("{}\n{}\n{rule}\n", heading(&item, version), muted(&file_labels(version))));
    }
    print(&out)
}

pub fn view(api: &Api, args: &VersionViewArgs) -> Result<()> {
    args.json.check(VERSION_FIELDS)?;
    let target = Target::resolve(args.target.as_deref())?;
    let item = api.mod_detail(&target.slug)?.item;
    let version = target.version(&item, &args.branch)?;

    if args.json.wanted() {
        return print_json(&args.json, VERSION_FIELDS, item.version_json(version));
    }
    if !is_terminal() {
        return print(&plain(&item, version));
    }
    let rule = hairline();
    let mut out = format!("{}\n{}\n", bold(&clean_line(&item.name)), heading(&item, version));
    if !version.rejection_reason.is_empty() {
        out.push_str(&format!("{}\n", tone(Tone::Danger, &clean_line(&version.rejection_reason))));
    }
    out.push_str(&format!("{rule}\n"));
    for file in &version.files {
        out.push_str(&format!("{}  {}\n", accent(&file.index.to_string()), files::label(file)));
    }
    if !version.changelog.trim().is_empty() {
        out.push_str(&format!("{rule}\n{}\n", markdown::render(&version.changelog)));
    }
    print(&out)
}

pub fn create(api: &Api, args: &VersionCreateArgs) -> Result<()> {
    let target = Target::resolve(Some(&args.target))?;
    let version = target.version.as_deref().context("Which version? Pass MOD@VERSION, such as quartz@1.2.0.")?;
    let mut body = release_body(&args.release, version)?;
    let item = api.mod_detail(&target.slug)?.item;
    let branch_id = target.branch_id(&item, &args.branch)?.unwrap_or(&item.default_branch_id);
    body.insert("branchId".into(), branch_id.into());
    let saved = api.post(&["mods", &item.slug, "versions"], &Value::Object(body))?;
    let branch = item.branch(branch_id).map_or("", |b| &b.name);
    let what = format!("{} {} in {}", clean_line(&item.name), numbered(version), clean_line(branch));
    published(api, &item.slug, &what, saved["version"]["isApproved"].as_bool().unwrap_or(false))
}

/// The version fields that both `version create` and `mod create` send.
pub fn release_body(release: &ReleaseArgs, version: &str) -> Result<Map<String, Value>> {
    let files = release.files.iter().map(|spec| file_json(spec)).collect::<Result<Vec<_>>>()?;
    let mut body = Map::new();
    body.insert("version".into(), version.into());
    body.insert("files".into(), files.into());
    body.insert("notify".into(), release.notify.as_str().into());
    if let Some(changelog) = read_text(release.changelog.as_deref(), release.changelog_file.as_deref())? {
        body.insert("changelog".into(), changelog.into());
    }
    if let Some(game_version) = &release.game_version {
        body.insert("gameVersion".into(), game_version.as_str().into());
    }
    Ok(body)
}

/// `[FOR,…=]URL`, where each FOR is a loader, an OS or else a game version.
fn file_json(spec: &str) -> Result<Value> {
    let (labels, url) = match spec.split_once('=') {
        Some((labels, url)) if !labels.contains("://") => (labels, url.trim()),
        _ => ("", spec.trim()),
    };
    if !url.starts_with("https://") && !url.starts_with("http://") {
        bail!("--file takes a download link (https://…), not \"{url}\". modlist.org does not host files.");
    }
    let mut file = Map::new();
    file.insert("url".into(), url.into());
    for label in labels.split(',').map(str::trim).filter(|l| !l.is_empty()) {
        let lower = label.to_ascii_lowercase();
        let (key, value, name) = if LOADERS.contains(&lower.as_str()) {
            ("loader", lower, "loader")
        } else if PLATFORMS.contains(&lower.as_str()) {
            ("platform", lower, "OS")
        } else {
            ("gameVersion", label.to_string(), "game version")
        };
        if file.insert(key.into(), value.into()).is_some() {
            bail!("--file names more than one {name}: {spec}");
        }
    }
    Ok(Value::Object(file))
}

pub fn read_text(text: Option<&str>, file: Option<&Path>) -> Result<Option<String>> {
    match (text, file) {
        (Some(text), _) => Ok(Some(text.to_string())),
        (None, Some(path)) => String::from_utf8(read_input(path)?)
            .map(Some)
            .with_context(|| format!("{} is not UTF-8 text", path.display())),
        (None, None) => Ok(None),
    }
}

/// Say where the submission went; the address goes to stdout for scripts.
pub fn published(api: &Api, slug: &str, what: &str, approved: bool) -> Result<()> {
    if approved {
        note(&format!("{} {what}", bold_tone(Tone::Success, "Published")));
    } else {
        note(&format!("{} {what}. A moderator reviews it before it goes live.", bold_tone(Tone::Warning, "Submitted")));
    }
    print(&format!("{}\n", api.site_url(&["mods", slug])))
}

/// Number and branch on the left, the day on the right.
fn heading(item: &Mod, version: &Version) -> String {
    let number = numbered(&version.version);
    let branch = clean_line(item.branch_name(version));
    let day = date(&version.created_at);
    // A beta branch called "beta" needs no badge
    let badge = state(version).filter(|(_, text)| !text.eq_ignore_ascii_case(&branch));
    let (state_plain, state_painted) =
        badge.map_or_else(Default::default, |(t, text)| (format!("  {text}"), format!("  {}", tone(t, text))));
    edges(
        (
            &format!("{number}  {branch}{state_plain}"),
            &format!("{}  {}{state_painted}", bold(&number), accent(&branch)),
        ),
        (&day, &muted(&day)),
    )
}

fn state(version: &Version) -> Option<(Tone, &'static str)> {
    if !version.rejection_reason.is_empty() {
        Some((Tone::Danger, "Rejected"))
    } else if !version.is_approved {
        Some((Tone::Warning, "Pending Approval"))
    } else if version.is_beta {
        Some((Tone::Warning, "Beta"))
    } else {
        None
    }
}

fn file_labels(version: &Version) -> String {
    version.files.iter().map(files::label).collect::<Vec<_>>().join(", ")
}

fn plain(item: &Mod, version: &Version) -> String {
    let mut out = String::new();
    let mut push = |label: &str, value: &str| out.push_str(&format!("{label}:\t{}\n", clean_line(value)));
    push("mod", &item.slug);
    push("version", &version.version);
    push("branch", item.branch_name(version));
    push("state", state(version).map_or("", |(_, s)| s));
    push("created", &version.created_at);
    for file in &version.files {
        push(&format!("file {}", file.index), &files::label(file));
    }
    out.push_str("--\n");
    out.push_str(&clean(&version.changelog));
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn file_specs() {
        let file = |spec| file_json(spec).ok();
        assert_eq!(file("https://x.io/a.zip?b=c"), Some(json!({ "url": "https://x.io/a.zip?b=c" })));
        assert_eq!(
            file("UMM, windows ,r128=https://x.io/a.zip"),
            Some(json!({ "url": "https://x.io/a.zip", "loader": "umm", "platform": "windows", "gameVersion": "r128" }))
        );
        assert_eq!(file("bepinex=http://x.io/a=b"), Some(json!({ "url": "http://x.io/a=b", "loader": "bepinex" })));
        assert_eq!(file("umm,bepinex=https://x.io/a.zip"), None);
        assert_eq!(file("./Quartz.zip"), None);
        assert_eq!(file("umm=Quartz.zip"), None);
    }
}
