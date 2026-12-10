use anyhow::{Context, Result, bail};
use serde_json::{Map, Value, json};

use crate::api::Api;
use crate::cli::{BranchCreateArgs, BranchDeleteArgs, BranchEditArgs, BranchListArgs};
use crate::commands::mods::numbered;
use crate::model::{BRANCH_FIELDS, Branch, Mod};
use crate::output::{is_terminal, note, print, print_json, tsv};
use crate::style::{Tone, accent, bold, bold_tone, clean_line, edges, hairline, muted, tone};
use crate::target::{Target, find_branch};

pub fn list(api: &Api, args: &BranchListArgs) -> Result<()> {
    args.json.check(BRANCH_FIELDS)?;
    let target = Target::resolve(args.target.as_deref())?;
    let item = api.mod_detail(&target.slug)?.item;

    if args.json.wanted() {
        let values = item.branches.iter().map(|b| item.branch_json(b)).collect();
        return print_json(&args.json, BRANCH_FIELDS, Value::Array(values));
    }
    if !is_terminal() {
        let line = |b: &Branch| {
            let role = if b.is_default {
                "default"
            } else if b.is_beta {
                "beta"
            } else {
                ""
            };
            let synced = b.synced_branch_id.as_deref().and_then(|id| item.branch(id)).map_or("", |x| x.name.as_str());
            let latest = item.latest(Some(&b.id)).map_or("", |v| v.version.as_str());
            tsv(&[&b.name, role, synced, latest, &b.description])
        };
        return print(&item.branches.iter().map(line).collect::<String>());
    }
    if item.branches.is_empty() {
        note("No branches yet.");
        return Ok(());
    }
    let rule = hairline();
    let mut out = format!("{}\n{rule}\n", bold(&clean_line(&item.name)));
    for b in &item.branches {
        out.push_str(&format!("{}\n", branch_row(&item, b)));
        if !b.description.trim().is_empty() {
            out.push_str(&format!("{}\n", muted(&clean_line(&b.description))));
        }
        out.push_str(&format!("{rule}\n"));
    }
    print(&out)
}

pub fn create(api: &Api, args: &BranchCreateArgs) -> Result<()> {
    let target = Target::resolve(args.target.as_deref())?;
    let name = args.name.trim();
    if name.is_empty() {
        bail!("Branch name cannot be empty.");
    }
    let mut body = Map::new();
    body.insert("name".into(), name.into());
    if let Some(desc) = &args.description {
        body.insert("description".into(), desc.as_str().into());
    }
    api.post(&["mods", &target.slug, "branches"], &Value::Object(body))?;
    note(&format!("{} branch {} on {}", bold_tone(Tone::Success, "Created"), clean_line(name), target.slug));
    print(&format!("{}\n", api.site_url(&["mods", &target.slug])))
}

pub fn edit(api: &Api, args: &BranchEditArgs) -> Result<()> {
    if args.rename.is_none()
        && args.description.is_none()
        && !args.default
        && !args.set_beta
        && !args.unset_beta
        && args.sync.is_none()
        && !args.no_sync
    {
        bail!(
            "Nothing to change. Pass --sync, --no-sync, --rename, --description, --default, --set-beta or --unset-beta."
        );
    }
    let target = Target::resolve(args.target.as_deref())?;
    let item = api.mod_detail(&target.slug)?.item;
    let branch_id = target.branch_id(&item, &args.branch)?.context("Which branch? Pass -b <BRANCH> or --beta.")?;
    let branch = item.branch(branch_id).context("Branch not found.")?;

    let mut body = Map::new();
    if let Some(name) = &args.rename {
        body.insert("name".into(), name.trim().into());
    }
    if let Some(desc) = &args.description {
        body.insert("description".into(), desc.as_str().into());
    }
    if args.default {
        body.insert("isDefault".into(), json!(true));
    }
    if args.set_beta {
        body.insert("isBeta".into(), json!(true));
    } else if args.unset_beta {
        body.insert("isBeta".into(), json!(false));
    }
    if let Some(sync_name) = &args.sync {
        let sync_target = find_branch(&item, sync_name)?;
        body.insert("syncedBranchId".into(), sync_target.id.clone().into());
    } else if args.no_sync {
        body.insert("syncedBranchId".into(), Value::Null);
    }

    api.put(&["mods", &item.slug, "branches", branch_id], &Value::Object(body))?;
    note(&format!(
        "{} branch {} on {}",
        bold_tone(Tone::Success, "Updated"),
        clean_line(&branch.name),
        clean_line(&item.name)
    ));
    print(&format!("{}\n", api.site_url(&["mods", &item.slug])))
}

pub fn delete(api: &Api, args: &BranchDeleteArgs) -> Result<()> {
    let target = Target::resolve(args.target.as_deref())?;
    let item = api.mod_detail(&target.slug)?.item;
    let branch_id = target.branch_id(&item, &args.branch)?.context("Which branch? Pass -b <BRANCH> or --beta.")?;
    let branch = item.branch(branch_id).context("Branch not found.")?;
    api.delete(&["mods", &item.slug, "branches", branch_id])?;
    note(&format!(
        "{} branch {} from {}",
        bold_tone(Tone::Success, "Deleted"),
        clean_line(&branch.name),
        clean_line(&item.name)
    ));
    Ok(())
}

fn branch_row(item: &Mod, b: &Branch) -> String {
    let name = clean_line(&b.name);
    let mut plain_parts = vec![name.clone()];
    let mut painted_parts = vec![bold(&name)];
    if b.is_default {
        plain_parts.push("default".into());
        painted_parts.push(muted("default"));
    }
    if b.is_beta {
        plain_parts.push("beta".into());
        painted_parts.push(tone(Tone::Warning, "beta"));
    }
    if let Some(src) = b.synced_branch_id.as_deref().and_then(|id| item.branch(id)) {
        let text = format!("synced with {}", clean_line(&src.name));
        plain_parts.push(text.clone());
        painted_parts.push(accent(&text));
    }
    let latest = item.latest(Some(&b.id)).map_or(String::new(), |v| numbered(&v.version));
    edges((&plain_parts.join("  "), &painted_parts.join("  ")), (&latest, &muted(&latest)))
}
