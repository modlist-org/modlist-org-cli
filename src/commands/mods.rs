use anyhow::{Context, Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Map, Value, json};

use crate::api::{Api, ModQuery, PAGE_SIZE};
use crate::cli::{ModCreateArgs, ModDetails, ModEditArgs, ModListArgs, ModViewArgs};
use crate::commands::browse::open;
use crate::commands::versions;
use crate::labels;
use crate::markdown;
use crate::model::{Json, Mod};
use crate::output::{is_terminal, note, print, print_json, tsv};
use crate::style::{
    Tone, accent, bold, clean_line, edges, group_digits, hairline, muted, text_width, tone, truncate, width,
};
use crate::target::{Target, slug_of};

const MAX_TAGS: usize = 3;

pub fn list(api: &Api, args: &ModListArgs) -> Result<()> {
    args.json.check(Mod::FIELDS)?;
    if args.page > 1 && args.limit > PAGE_SIZE {
        bail!("--page can only be used with --limit up to {PAGE_SIZE}.");
    }
    let page = api.mods(&ModQuery {
        search: Some(args.query.join(" ")).filter(|q| !q.trim().is_empty()),
        games: args.game.clone(),
        categories: args.category.clone(),
        sort: args.sort.api_value(),
        limit: args.limit,
        page: args.page,
    })?;
    if args.json.wanted() {
        return print_json(&args.json, Mod::FIELDS, Value::Array(page.mods.iter().map(Json::json).collect()));
    }
    if !is_terminal() {
        return print(&page.mods.iter().map(line).collect::<String>());
    }
    if page.mods.is_empty() {
        if args.page > 1 && page.pagination.total > 0 {
            note(&format!(
                "No mods on page {} ({} mods total).",
                args.page,
                group_digits(page.pagination.total as u64)
            ));
        } else {
            note("No mods found.");
        }
        return Ok(());
    }
    let shown = page.mods.len();
    let page_size = if page.pagination.limit > 0 { page.pagination.limit } else { args.limit };
    let start = (args.page - 1) * page_size + 1;
    let end = start + shown - 1;
    let total = page.pagination.total.max(end);
    let count = match (args.page, shown, total) {
        (1, 1, 1) => "1 mod".to_string(),
        (1, s, t) if s == t => format!("{} mods", group_digits(t as u64)),
        (1, _, t) => {
            format!("{}–{} of {} mods", group_digits(start as u64), group_digits(end as u64), group_digits(t as u64))
        }
        (p, _, t) => {
            format!(
                "{}–{} of {} mods (page {p})",
                group_digits(start as u64),
                group_digits(end as u64),
                group_digits(t as u64)
            )
        }
    };
    let mut out = format!("{}\n{}", muted(&count), index(&page.mods));
    if end < total {
        let next_hint = if args.limit <= PAGE_SIZE {
            format!("Run with `--page {}` for more, or filter with a search query, `-g`, or `-c`.", args.page + 1)
        } else {
            "Filter with a search query, `-g`, or `-c`, or browse pages with `-L 100 --page 2`.".to_string()
        };
        out.push_str(&format!("{}\n", muted(&next_hint)));
    }
    print(&out)
}

fn line(item: &Mod) -> String {
    let version = item.latest(None).map_or("", |v| &v.version);
    tsv(&[&item.slug, &item.name, version, &item.downloads.to_string(), &item.games.join(","), &item.updated_at])
}

/// Index rows parted by hairlines, as on the home page: the mod on the left, its figures on the right.
pub fn index(mods: &[Mod]) -> String {
    let rule = hairline();
    let mut out = format!("{rule}\n");
    for item in mods {
        out.push_str(&row(item));
        out.push_str(&rule);
        out.push('\n');
    }
    out
}

fn row(item: &Mod) -> String {
    let downloads = group_digits(item.downloads);
    let version = item.latest(None).map_or(String::new(), |v| numbered(&v.version));
    let version = truncate(&version, 24);
    let figures = text_width(&downloads).max(text_width(&version)) + 2;
    let room = width().saturating_sub(figures);

    let badge = badge(item);
    let badge_width = badge.map_or(0, |(_, text)| text.len() + 2);
    let name = truncate(&clean_line(&item.name), room.saturating_sub(badge_width));
    // The slug is what other commands take; show it when the name does not already say it
    let slug = clean_line(&item.slug);
    let slug = if name.to_lowercase() == slug || text_width(&name) + badge_width + slug.len() + 2 > room {
        String::new()
    } else {
        format!("  {slug}")
    };
    let (badge_plain, badge_painted) =
        badge.map_or_else(Default::default, |(t, text)| (format!("  {text}"), format!("  {}", tone(t, text))));

    let check = if item.is_verified() { " ✓" } else { "" };
    let credits = truncate(&clean_line(&item.credits().join(", ")), room.saturating_sub(check.len()));
    let summary = truncate(&clean_line(&item.summary), width());

    let mut out = String::new();
    let mut push = |text: &str| {
        out.push_str(text);
        out.push('\n');
    };
    push(&edges(
        (&format!("{name}{slug}{badge_plain}"), &format!("{}{}{badge_painted}", bold(&name), muted(&slug))),
        (&downloads, &bold(&downloads)),
    ));
    push(&edges(
        (&format!("{credits}{check}"), &format!("{}{}", muted(&credits), accent(check))),
        (&version, &muted(&version)),
    ));
    if !summary.is_empty() {
        push(&summary);
    }
    push(&tags(item));
    out
}

fn badge(item: &Mod) -> Option<(Tone, &'static str)> {
    if !item.is_approved {
        return Some(if item.rejection_reason.is_empty() {
            (Tone::Warning, "Pending Approval")
        } else {
            (Tone::Danger, "Rejected")
        });
    }
    item.is_featured.then_some((Tone::Warning, "Featured"))
}

fn tags(item: &Mod) -> String {
    let games: Vec<String> = item.games.iter().map(|g| clean_line(labels::game(g))).collect();
    let mut categories: Vec<String> =
        item.categories.iter().take(MAX_TAGS).map(|c| clean_line(labels::category(c))).collect();
    if item.categories.len() > MAX_TAGS {
        categories.push(format!("+{}", item.categories.len() - MAX_TAGS));
    }
    let games = truncate(&games.join(" · "), width());
    let rest = if categories.is_empty() { String::new() } else { format!(" · {}", categories.join(" · ")) };
    let rest = truncate(&rest, width().saturating_sub(text_width(&games)).max(1));
    format!("{}{}", accent(&games), muted(&rest))
}

/// "v1.2.0", without doubling a v the author wrote.
pub fn numbered(version: &str) -> String {
    let version = clean_line(version);
    if version.starts_with(['v', 'V']) { version } else { format!("v{version}") }
}

pub fn view(api: &Api, args: &ModViewArgs) -> Result<()> {
    args.json.check(Mod::FIELDS)?;
    let target = Target::resolve(args.target.as_deref())?;
    if args.web {
        return open(&api.site_url(&["mods", &target.slug]));
    }
    let item = api.mod_detail(&target.slug)?.item;
    if args.json.wanted() {
        return print_json(&args.json, Mod::FIELDS, item.json());
    }
    let url = api.site_url(&["mods", &item.slug]);
    print(&if is_terminal() { page(&item, url.as_str()) } else { plain_page(&item, url.as_str()) })
}

fn details(body: &mut Map<String, Value>, args: &ModDetails) -> Result<()> {
    if let Some(text) = versions::read_text(args.description.as_deref(), args.description_file.as_deref())? {
        body.insert("description".into(), text.into());
    }
    for (key, value) in [("sourceUrl", &args.source_url), ("communityUrl", &args.community_url)] {
        if let Some(url) = value {
            body.insert(key.into(), json!(url));
        }
    }
    if let Some(path) = &args.logo {
        let extension = path.extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
        let mime = match extension.as_str() {
            "jpg" | "jpeg" => "jpeg",
            "svg" => "svg+xml",
            "png" | "webp" | "gif" | "avif" => &extension,
            _ => bail!("Unsupported logo format: {}", path.display()),
        };
        let bytes = std::fs::read(path).with_context(|| format!("Cannot read {}", path.display()))?;
        if bytes.is_empty() || bytes.len() > 1024 * 1024 {
            bail!("The logo must be between 1 byte and 1 MiB.");
        }
        body.insert("logo".into(), format!("data:image/{mime};base64,{}", STANDARD.encode(bytes)).into());
    }
    if let Some(path) = &args.translations_file {
        let file = std::fs::File::open(path).with_context(|| format!("Cannot read {}", path.display()))?;
        let translations: Map<String, Value> = serde_json::from_reader(file).context("Invalid translations JSON")?;
        for (locale, entry) in &translations {
            let fields = entry.as_object().context("Expected a translation object")?;
            if !matches!(locale.as_str(), "en-US" | "ko-KR" | "zh-CN")
                || fields.is_empty()
                || fields.iter().any(|(k, v)| !matches!(k.as_str(), "summary" | "description") || !v.is_string())
            {
                bail!("Expected en-US, ko-KR or zh-CN with summary and/or description strings.");
            }
        }
        body.insert("translations".into(), Value::Object(translations));
    }
    Ok(())
}

pub fn edit(api: &Api, args: &ModEditArgs) -> Result<()> {
    let target = Target::resolve(args.target.as_deref())?;
    let mut body = Map::new();
    details(&mut body, &args.details)?;
    if let Some(name) = &args.name {
        body.insert("name".into(), json!(name));
    }
    if let Some(summary) = &args.summary {
        body.insert("summary".into(), json!(summary));
    }
    if !args.game.is_empty() {
        body.insert("games".into(), json!(args.game));
    }
    if !args.category.is_empty() {
        body.insert("categories".into(), json!(args.category));
    }
    if args.remove_logo {
        body.insert("logo".into(), json!(""));
    }
    if body.is_empty() {
        bail!("Supply at least one detail to edit.");
    }
    api.put(&["mods", &target.slug], &Value::Object(body))?;
    print(&format!("{}\n", api.site_url(&["mods", &target.slug])))
}

pub fn create(api: &Api, args: &ModCreateArgs) -> Result<()> {
    let target = Target::resolve(Some(&args.target))?;
    let version = target.version.as_deref().context("Which first version? Pass SLUG@VERSION, such as quartz@1.0.0.")?;
    let mut body = versions::release_body(&args.release, version)?;
    details(&mut body, &args.details)?;
    let fields = json!({
        "slug": target.slug,
        "name": args.name,
        "summary": args.summary,
        "games": args.game,
        "categories": args.category,
        "isBeta": args.beta,
    });
    body.extend(fields.as_object().cloned().unwrap_or_default());
    if let Some(org) = &args.org {
        body.insert("organizationId".into(), api.org_detail(slug_of(org, "orgs"))?.organization.id.into());
    }
    let saved = api.post(&["mods"], &Value::Object(body))?;
    let slug = saved["mod"]["slug"].as_str().unwrap_or(&target.slug);
    let what = format!("{} {}", clean_line(&args.name), numbered(version));
    versions::published(api, slug, &what, saved["mod"]["isApproved"].as_bool().unwrap_or(false))
}

fn facts(item: &Mod) -> Vec<(&'static str, String)> {
    let join = |items: Vec<&str>| clean_line(&items.join(", "));
    let branches: Vec<String> = item
        .branches
        .iter()
        .map(|b| match b.synced_branch_id.as_deref().and_then(|id| item.branch(id)) {
            Some(src) => format!("{} (synced with {})", b.name, src.name),
            None => b.name.clone(),
        })
        .collect();
    let mut facts = vec![
        ("Creators", join(item.credits())),
        ("Game", join(item.games.iter().map(|g| labels::game(g)).collect())),
        ("Categories", join(item.categories.iter().map(|c| labels::category(c)).collect())),
        ("Branches", if branches.len() > 1 { clean_line(&branches.join(", ")) } else { String::new() }),
        ("Dependencies", join(item.dependencies.iter().map(String::as_str).collect())),
        ("Updated", date(&item.updated_at)),
        ("Source Code", clean_line(&item.source_url)),
        ("Community", clean_line(&item.community_url)),
    ];
    facts.retain(|(_, value)| !value.is_empty());
    facts
}

fn page(item: &Mod, url: &str) -> String {
    let mut out = String::new();
    let badge = badge(item).map_or(String::new(), |(t, text)| format!("  {}", tone(t, text)));
    out.push_str(&format!("{}{badge}\n", bold(&clean_line(&item.name))));
    if !item.rejection_reason.is_empty() {
        out.push_str(&format!("{}\n", tone(Tone::Danger, &clean_line(&item.rejection_reason))));
    }
    out.push_str(&format!("{}\n{}\n", clean_line(&item.summary), hairline()));

    let mut figures = vec![(group_digits(item.downloads), "Downloads")];
    if let Some(latest) = item.latest(None) {
        figures.push((numbered(&latest.version), "Latest version"));
    }
    let bar = format!(" {} ", tone(Tone::Rule, "│"));
    let column = |text: &str, label: &str, width: usize| format!("{text}{}", " ".repeat(width - text_width(label)));
    let widths: Vec<usize> = figures.iter().map(|(v, l)| text_width(v).max(text_width(l))).collect();
    let values: Vec<String> = figures.iter().zip(&widths).map(|((v, _), w)| column(&bold(v), v, *w)).collect();
    let names: Vec<String> = figures.iter().zip(&widths).map(|((_, l), w)| column(&muted(l), l, *w)).collect();
    out.push_str(&format!("{}\n{}\n{}\n", values.join(&bar), names.join(&bar), hairline()));

    let facts = facts(item);
    let label_width = facts.iter().map(|(label, _)| label.len()).max().unwrap_or(0);
    for (label, value) in &facts {
        out.push_str(&format!("{}  {value}\n", muted(&format!("{label:label_width$}"))));
    }
    if !item.description.trim().is_empty() {
        out.push_str(&format!("{}\n{}\n", hairline(), markdown::render(&item.description)));
    }
    out.push_str(&format!("{}\n{}\n", hairline(), accent(url)));
    out
}

fn plain_page(item: &Mod, url: &str) -> String {
    let mut out = String::new();
    let mut push = |label: &str, value: &str| out.push_str(&format!("{label}:\t{}\n", clean_line(value)));
    push("name", &item.name);
    push("slug", &item.slug);
    push("summary", &item.summary);
    push("version", item.latest(None).map_or("", |v| &v.version));
    push("downloads", &item.downloads.to_string());
    for (label, value) in facts(item) {
        push(&label.to_lowercase(), &value);
    }
    push("url", url);
    out.push_str("--\n");
    out.push_str(&crate::style::clean(&item.description));
    out.push('\n');
    out
}

/// The day of an ISO timestamp.
pub fn date(timestamp: &str) -> String {
    clean_line(timestamp.split('T').next().unwrap_or_default())
}
