use anyhow::Result;
use serde_json::Value;

use crate::api::Api;
use crate::cli::{VersionListArgs, VersionViewArgs};
use crate::commands::mods::{date, numbered};
use crate::files;
use crate::markdown;
use crate::model::{Mod, VERSION_FIELDS, Version};
use crate::output::{is_terminal, note, print, print_json, tsv};
use crate::style::{Tone, accent, bold, clean, clean_line, edges, hairline, muted, tone};
use crate::target::Target;

pub fn list(api: &Api, args: &VersionListArgs) -> Result<()> {
    args.json.check(VERSION_FIELDS)?;
    let target = Target::resolve(args.target.as_deref())?;
    let item = api.mod_detail(&target.slug)?.item;
    // A list shows every branch unless one is asked for here; the project's branch is for publishing
    let branch = Target { branch: None, ..target }.branch_id(&item, &args.branch)?;
    let versions: Vec<&Version> =
        item.versions.iter().filter(|v| branch.is_none_or(|id| v.branch_id == id)).take(args.limit).collect();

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
