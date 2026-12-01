use anyhow::Result;
use serde_json::Value;

use crate::api::Api;
use crate::cli::{OrgListArgs, OrgViewArgs};
use crate::commands::browse::open;
use crate::commands::mods::index;
use crate::model::{Json, OrgDetail, OrgMember, OrgSummary};
use crate::output::{is_terminal, note, print, print_json, tsv};
use crate::style::{bold, clean_line, edges, hairline, muted, truncate, width};
use crate::target::slug_of;

pub fn list(api: &Api, args: &OrgListArgs) -> Result<()> {
    args.json.check(OrgSummary::FIELDS)?;
    let orgs = api.orgs()?.organizations;
    if args.json.wanted() {
        return print_json(&args.json, OrgSummary::FIELDS, Value::Array(orgs.iter().map(Json::json).collect()));
    }
    if !is_terminal() {
        let line = |o: &OrgSummary| tsv(&[&o.slug, &o.name, &o.mod_count.to_string(), &o.member_count.to_string()]);
        return print(&orgs.iter().map(line).collect::<String>());
    }
    if orgs.is_empty() {
        note("No organizations yet.");
        return Ok(());
    }
    let rule = hairline();
    let mut out = format!("{rule}\n");
    for org in &orgs {
        out.push_str(&row(org));
        out.push_str(&format!("{rule}\n"));
    }
    print(&out)
}

fn row(org: &OrgSummary) -> String {
    let counts = format!("{} · {}", counted(org.mod_count, "mod"), counted(org.member_count, "member"));
    let room = width().saturating_sub(counts.len() + 2);
    let name = truncate(&clean_line(&org.name), room);
    let slug = clean_line(&org.slug);
    let slug = if name.to_lowercase() == slug { String::new() } else { format!("  {slug}") };
    let heading =
        edges((&format!("{name}{slug}"), &format!("{}{}", bold(&name), muted(&slug))), (&counts, &muted(&counts)));
    match truncate(&clean_line(&org.description), width()) {
        description if description.is_empty() => format!("{heading}\n"),
        description => format!("{heading}\n{description}\n"),
    }
}

fn counted(n: u64, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

pub fn view(api: &Api, args: &OrgViewArgs) -> Result<()> {
    args.json.check(OrgDetail::FIELDS)?;
    let slug = slug_of(&args.target, "orgs").to_lowercase();
    if args.web {
        return open(&api.site_url(&["orgs", &slug]));
    }
    let detail = api.org_detail(&slug)?;
    if args.json.wanted() {
        return print_json(&args.json, OrgDetail::FIELDS, detail.json());
    }
    let org = &detail.organization;
    let member = |m: &OrgMember| match m.role.as_str() {
        "owner" => format!("{} (owner)", m.user.display_name()),
        _ => m.user.display_name().to_string(),
    };
    let members = clean_line(&org.members.iter().map(member).collect::<Vec<_>>().join(", "));

    if !is_terminal() {
        let mut out = format!("name:\t{}\nslug:\t{}\n", clean_line(&org.name), clean_line(&org.slug));
        out.push_str(&format!("description:\t{}\nmembers:\t{members}\n--\n", clean_line(&org.description)));
        for item in &detail.mods {
            out.push_str(&tsv(&[&item.slug, &item.name, &item.downloads.to_string()]));
        }
        return print(&out);
    }
    let mut out = format!("{}\n", bold(&clean_line(&org.name)));
    if !org.description.trim().is_empty() {
        out.push_str(&format!("{}\n", clean_line(&org.description)));
    }
    out.push_str(&format!("{}  {members}\n", muted("Members")));
    if detail.mods.is_empty() {
        out.push_str(&format!("{}\n", muted("This organization has no mods yet.")));
    } else {
        out.push_str(&index(&detail.mods));
    }
    print(&out)
}
