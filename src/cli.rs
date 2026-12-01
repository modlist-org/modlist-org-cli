//! The command line, shaped like `gh`.

use anyhow::{Result, bail};
use clap::builder::{PossibleValuesParser, Styles, styling::Style};
use clap::{Args, Parser, Subcommand, ValueEnum};
use clap_complete::Shell;

use crate::labels::{CATEGORIES, GAMES, LOADERS, PLATFORMS};
use crate::style::Tone;

fn styles() -> Styles {
    let accent = Style::new().fg_color(Some(Tone::Accent.color()));
    Styles::styled()
        .header(Style::new().bold())
        .usage(Style::new().bold())
        .literal(accent)
        .placeholder(Style::new().fg_color(Some(Tone::Muted.color())))
        .valid(accent)
        .invalid(Style::new().fg_color(Some(Tone::Danger.color())))
        .error(Style::new().bold().fg_color(Some(Tone::Danger.color())))
}

/// Browse, download and manage mods on modlist.org.
#[derive(Parser)]
#[command(name = "modlist", version, styles = styles(), max_term_width = 100, after_help = ENVIRONMENT)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

const ENVIRONMENT: &str = "\
Environment:
  MODLIST_TOKEN  Token sent to modlist.org
  MODLIST_HOST   Server to use instead of https://modlist.org
  NO_COLOR       Turn colours off

A .modlist.toml with `mod = \"slug\"` names the mod for commands run below it.";

#[derive(Subcommand)]
pub enum Command {
    /// List and view mods
    #[command(subcommand)]
    Mod(ModCommand),
    /// List, view and download a mod's versions
    #[command(subcommand)]
    Version(VersionCommand),
    /// List and view organizations
    #[command(subcommand)]
    Org(OrgCommand),
    /// Search mods (short for `mod list`)
    Search(ModListArgs),
    /// Download a mod (short for `version download`)
    Download(DownloadArgs),
    /// Open a mod, or the site, in the browser
    Browse(BrowseArgs),
    /// Make a raw request to the modlist.org API
    Api(ApiArgs),
    /// Print a shell completion script
    Completion { shell: Shell },
}

#[derive(Subcommand)]
pub enum ModCommand {
    /// List mods
    #[command(visible_alias = "ls")]
    List(ModListArgs),
    /// Show a mod
    View(ModViewArgs),
}

#[derive(Subcommand)]
pub enum VersionCommand {
    /// List a mod's versions
    #[command(visible_alias = "ls")]
    List(VersionListArgs),
    /// Show a version's files and changelog
    View(VersionViewArgs),
    /// Download a version's file
    Download(DownloadArgs),
}

#[derive(Subcommand)]
pub enum OrgCommand {
    /// List organizations
    #[command(visible_alias = "ls")]
    List(OrgListArgs),
    /// Show an organization and its mods
    View(OrgViewArgs),
}

#[derive(Args)]
pub struct ModListArgs {
    /// Words to look for in names, summaries and slugs
    pub query: Vec<String>,
    /// Only mods for a game (repeatable)
    #[arg(short, long, value_delimiter = ',', value_parser = PossibleValuesParser::new(GAMES))]
    pub game: Vec<String>,
    /// Only mods in a category (repeatable)
    #[arg(short, long, value_delimiter = ',', value_parser = PossibleValuesParser::new(CATEGORIES))]
    pub category: Vec<String>,
    /// Order; featured mods always come first
    #[arg(short, long, value_enum, default_value_t = Sort::Downloads)]
    pub sort: Sort,
    /// Most mods to show
    #[arg(short = 'L', long, default_value_t = 30, value_parser = parse_limit)]
    pub limit: usize,
    #[command(flatten)]
    pub json: JsonArgs,
}

fn parse_limit(text: &str) -> Result<usize, String> {
    match text.parse() {
        Ok(limit) if limit > 0 => Ok(limit),
        _ => Err("must be a number above 0".into()),
    }
}

#[derive(ValueEnum, Clone, Copy)]
pub enum Sort {
    Downloads,
    Updated,
    Created,
    Name,
}

impl Sort {
    pub fn api_value(self) -> &'static str {
        match self {
            Self::Downloads => "downloads_desc",
            Self::Updated => "updated",
            Self::Created => "created",
            Self::Name => "name_asc",
        }
    }
}

#[derive(Args)]
pub struct ModViewArgs {
    /// Slug or URL [default: the mod in .modlist.toml]
    #[arg(value_name = "MOD")]
    pub target: Option<String>,
    /// Open it in the browser
    #[arg(short, long)]
    pub web: bool,
    #[command(flatten)]
    pub json: JsonArgs,
}

#[derive(Args)]
pub struct VersionListArgs {
    /// Slug or URL [default: the mod in .modlist.toml]
    #[arg(value_name = "MOD")]
    pub target: Option<String>,
    #[command(flatten)]
    pub branch: BranchArgs,
    /// Most versions to show
    #[arg(short = 'L', long, default_value_t = 30, value_parser = parse_limit)]
    pub limit: usize,
    #[command(flatten)]
    pub json: JsonArgs,
}

#[derive(Args)]
pub struct VersionViewArgs {
    /// Slug or URL, optionally with a version: MOD@VERSION [default: the mod in .modlist.toml]
    #[arg(value_name = "MOD[@VERSION]")]
    pub target: Option<String>,
    #[command(flatten)]
    pub branch: BranchArgs,
    #[command(flatten)]
    pub json: JsonArgs,
}

#[derive(Args)]
pub struct BranchArgs {
    /// Branch to look in
    #[arg(short, long)]
    pub branch: Option<String>,
    /// Look in the beta branch
    #[arg(long, conflicts_with = "branch")]
    pub beta: bool,
}

#[derive(Args)]
pub struct DownloadArgs {
    /// Slug or URL, optionally with a version: MOD@VERSION [default: the mod in .modlist.toml]
    #[arg(value_name = "MOD[@VERSION]")]
    pub target: Option<String>,
    #[command(flatten)]
    pub branch: BranchArgs,
    /// Mod loader the file is for
    #[arg(short, long, value_parser = PossibleValuesParser::new(LOADERS))]
    pub loader: Option<String>,
    /// OS the file is for [default: this one]
    #[arg(short, long, value_parser = PossibleValuesParser::new(PLATFORMS))]
    pub platform: Option<String>,
    /// Game version the file is for
    #[arg(short, long)]
    pub game_version: Option<String>,
    /// Exact file, by the number `version view` shows
    #[arg(short, long, conflicts_with_all = ["loader", "platform", "game_version"])]
    pub file: Option<usize>,
    /// Directory to save in
    #[arg(short = 'D', long, default_value = ".")]
    pub dir: std::path::PathBuf,
    /// File to save as; `-` writes to standard output
    #[arg(short = 'O', long, conflicts_with = "dir")]
    pub output: Option<std::path::PathBuf>,
    /// Overwrite an existing file
    #[arg(long)]
    pub clobber: bool,
}

#[derive(Args)]
pub struct OrgListArgs {
    #[command(flatten)]
    pub json: JsonArgs,
}

#[derive(Args)]
pub struct OrgViewArgs {
    /// Slug or URL
    #[arg(value_name = "ORG")]
    pub target: String,
    /// Open it in the browser
    #[arg(short, long)]
    pub web: bool,
    #[command(flatten)]
    pub json: JsonArgs,
}

#[derive(Args)]
pub struct BrowseArgs {
    /// Slug or URL [default: the mod in .modlist.toml, or else the home page]
    #[arg(value_name = "MOD")]
    pub target: Option<String>,
    /// Print the address instead of opening it
    #[arg(short, long)]
    pub no_browser: bool,
}

#[derive(Args)]
pub struct ApiArgs {
    /// Path below /api, such as `mods/quartz`
    pub endpoint: String,
    /// HTTP method [default: GET, or POST with a body]
    #[arg(short = 'X', long)]
    pub method: Option<String>,
    /// Add a parameter; true, false, null and integers are typed (key=value)
    #[arg(short = 'F', long = "field", value_name = "KEY=VALUE")]
    pub fields: Vec<String>,
    /// Add a string parameter (key=value)
    #[arg(short = 'f', long = "raw-field", value_name = "KEY=VALUE")]
    pub raw_fields: Vec<String>,
    /// File to send as the body; `-` reads standard input
    #[arg(long, conflicts_with_all = ["fields", "raw_fields"])]
    pub input: Option<std::path::PathBuf>,
    /// Show the response's status and headers
    #[arg(short, long)]
    pub include: bool,
    /// Filter the response with a jq expression
    #[arg(short = 'q', long)]
    pub jq: Option<String>,
}

#[derive(Args)]
pub struct JsonArgs {
    /// Print JSON with these fields; without any, list them
    #[arg(long, value_name = "FIELDS", num_args = 0..=1, default_missing_value = "")]
    pub json: Option<String>,
    /// Filter the JSON with a jq expression
    #[arg(short = 'q', long, requires = "json")]
    pub jq: Option<String>,
}

impl JsonArgs {
    pub fn wanted(&self) -> bool {
        self.json.is_some()
    }

    /// Reject unknown fields before any request is made.
    pub fn check(&self, known: &[&str]) -> Result<()> {
        if self.wanted() { self.fields(known).map(drop) } else { Ok(()) }
    }

    pub fn fields(&self, known: &[&str]) -> Result<Vec<String>> {
        let list = || known.iter().map(|f| format!("\n  {f}")).collect::<String>();
        let fields: Vec<String> = self
            .json
            .as_deref()
            .unwrap_or_default()
            .split(',')
            .map(|f| f.trim().to_string())
            .filter(|f| !f.is_empty())
            .collect();
        if fields.is_empty() {
            bail!("Choose fields for --json, separated by commas:{}", list());
        }
        if let Some(unknown) = fields.iter().find(|f| !known.contains(&f.as_str())) {
            bail!("Unknown --json field \"{unknown}\". Fields:{}", list());
        }
        Ok(fields)
    }
}
