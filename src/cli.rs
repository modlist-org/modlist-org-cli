//! The command line, shaped like `gh`.

use anyhow::{Result, bail};
use clap::builder::{PossibleValuesParser, Styles, styling::Style};
use clap::{Args, Parser, Subcommand, ValueEnum};
use clap_complete::Shell;

use crate::api::MAX_MOD_LIMIT;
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
  MODLIST_TOKEN               Token sent to modlist.org, instead of the one `auth login` saved
  MODLIST_HOST                Server to use instead of https://modlist.org
  MODLIST_NO_UPDATE_NOTIFIER  Turn off periodic update notices
  NO_COLOR                    Turn colours off

A .modlist.toml with `mod = \"slug\"` names the mod for commands run below it.";

#[derive(Subcommand)]
pub enum Command {
    /// List and view mods
    #[command(subcommand)]
    Mod(ModCommand),
    /// List, view and download a mod's versions
    #[command(subcommand)]
    Version(VersionCommand),
    /// List, create, edit and sync a mod's branches
    #[command(subcommand)]
    Branch(BranchCommand),
    /// List and view organizations
    #[command(subcommand)]
    Org(OrgCommand),
    /// Log in to modlist.org, and out again
    #[command(subcommand)]
    Auth(AuthCommand),
    /// Search mods (short for `mod list`)
    Search(ModListArgs),
    /// Download a mod (short for `version download`)
    Download(DownloadArgs),
    /// Open a mod, or the site, in the browser
    Browse(BrowseArgs),
    /// Make a raw request to the modlist.org API
    Api(ApiArgs),
    /// Update modlist to a newer release
    Update(UpdateArgs),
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
    /// Submit a new mod with its first version
    Create(Box<ModCreateArgs>),
    /// Update the supplied mod details
    Edit(Box<ModEditArgs>),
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
    /// Publish a new version
    Create(VersionCreateArgs),
}

#[derive(Subcommand)]
pub enum BranchCommand {
    /// List a mod's branches
    #[command(visible_alias = "ls")]
    List(BranchListArgs),
    /// Create a new branch
    Create(BranchCreateArgs),
    /// Edit or sync a branch
    Edit(BranchEditArgs),
    /// Delete a branch
    Delete(BranchDeleteArgs),
}

#[derive(Args)]
pub struct BranchListArgs {
    /// Slug or URL [default: the mod in .modlist.toml]
    #[arg(value_name = "MOD")]
    pub target: Option<String>,
    #[command(flatten)]
    pub json: JsonArgs,
}

#[derive(Args)]
pub struct BranchCreateArgs {
    /// Slug or URL [default: the mod in .modlist.toml]
    #[arg(value_name = "MOD")]
    pub target: Option<String>,
    /// Name for the new branch (e.g. alpha, beta)
    #[arg(short, long)]
    pub name: String,
    /// Optional branch description
    #[arg(short, long)]
    pub description: Option<String>,
}

#[derive(Args)]
pub struct BranchEditArgs {
    /// Slug or URL [default: the mod in .modlist.toml]
    #[arg(value_name = "MOD")]
    pub target: Option<String>,
    #[command(flatten)]
    pub branch: BranchArgs,
    /// Rename the branch
    #[arg(long)]
    pub rename: Option<String>,
    /// Update the branch description
    #[arg(short, long)]
    pub description: Option<String>,
    /// Make this the default branch
    #[arg(long)]
    pub default: bool,
    /// Make this the default beta branch
    #[arg(long, conflicts_with = "unset_beta")]
    pub set_beta: bool,
    /// Unset this as the default beta branch
    #[arg(long)]
    pub unset_beta: bool,
    /// Sync newer approved releases from another branch (name or id)
    #[arg(long, value_name = "BRANCH", conflicts_with = "no_sync")]
    pub sync: Option<String>,
    /// Stop syncing with another branch
    #[arg(long)]
    pub no_sync: bool,
}

#[derive(Args)]
pub struct BranchDeleteArgs {
    /// Slug or URL [default: the mod in .modlist.toml]
    #[arg(value_name = "MOD")]
    pub target: Option<String>,
    #[command(flatten)]
    pub branch: BranchArgs,
}

#[derive(Subcommand)]
pub enum AuthCommand {
    /// Log in with your browser and save the token
    Login,
    /// Forget the saved token
    Logout,
    /// Show who you are logged in as
    Status,
    /// Print the token, for MODLIST_TOKEN on another machine
    Token,
}

const FILE_HELP: &str = "\
A --file is a download link. Prefix it with what it is for, separated by commas:
a loader (melonloader, umm, bepinex), an OS (windows, macos, linux) or a game version.

Examples:
  modlist version create quartz@2.2.0 -f https://example.com/Quartz.zip
  modlist version create @2.2.0 -f melonloader,windows=https://example.com/Quartz-ML.zip \\
      -f umm=https://example.com/Quartz-UMM.zip --changelog-file CHANGELOG.md";

#[derive(Args)]
#[command(after_help = FILE_HELP)]
pub struct VersionCreateArgs {
    /// Slug or URL with the new version: MOD@VERSION; `@VERSION` uses the mod in .modlist.toml
    #[arg(value_name = "MOD@VERSION")]
    pub target: String,
    #[command(flatten)]
    pub branch: BranchArgs,
    #[command(flatten)]
    pub release: ReleaseArgs,
}

#[derive(Args)]
#[command(after_help = FILE_HELP)]
pub struct ModCreateArgs {
    /// Slug and first version: SLUG@VERSION
    #[arg(value_name = "SLUG@VERSION")]
    pub target: String,
    /// Display name
    #[arg(short, long)]
    pub name: String,
    /// One line about the mod
    #[arg(short, long)]
    pub summary: String,
    #[command(flatten)]
    pub details: ModDetails,
    /// Game it is for (repeatable)
    #[arg(short, long, required = true, value_delimiter = ',', value_parser = PossibleValuesParser::new(GAMES))]
    pub game: Vec<String>,
    /// Category (repeatable)
    #[arg(short, long, required = true, value_delimiter = ',', value_parser = PossibleValuesParser::new(CATEGORIES))]
    pub category: Vec<String>,
    /// Organization to publish under, by slug; you must be a member
    #[arg(long)]
    pub org: Option<String>,
    /// Put the first version in a beta branch
    #[arg(long)]
    pub beta: bool,
    #[command(flatten)]
    pub release: ReleaseArgs,
}

#[derive(Args)]
pub struct ModEditArgs {
    /// Slug or URL [default: the mod in .modlist.toml]
    #[arg(value_name = "MOD")]
    pub target: Option<String>,
    #[arg(short, long)]
    pub name: Option<String>,
    #[arg(short, long)]
    pub summary: Option<String>,
    #[arg(short, long, value_delimiter = ',', value_parser = PossibleValuesParser::new(GAMES))]
    pub game: Vec<String>,
    #[arg(short, long, value_delimiter = ',', value_parser = PossibleValuesParser::new(CATEGORIES))]
    pub category: Vec<String>,
    /// Remove the current logo
    #[arg(long, conflicts_with = "logo")]
    pub remove_logo: bool,
    #[command(flatten)]
    pub details: ModDetails,
}

#[derive(Args)]
pub struct ModDetails {
    /// Description in Markdown
    #[arg(short, long, conflicts_with = "description_file")]
    pub description: Option<String>,
    /// Read the description from a file; `-` reads standard input
    #[arg(long, value_name = "PATH")]
    pub description_file: Option<std::path::PathBuf>,
    /// Upload a PNG, JPEG, GIF, WebP, AVIF or SVG logo (up to 1 MiB)
    #[arg(long, value_name = "PATH")]
    pub logo: Option<std::path::PathBuf>,
    /// Replace translations from a JSON file keyed by en-US, ko-KR or zh-CN
    #[arg(long, value_name = "PATH")]
    pub translations_file: Option<std::path::PathBuf>,
    /// Link to the source code
    #[arg(long, value_name = "URL")]
    pub source_url: Option<String>,
    /// Link to a community, such as a Discord server
    #[arg(long, value_name = "URL")]
    pub community_url: Option<String>,
}

#[derive(Args)]
pub struct ReleaseArgs {
    /// Discord announcement: mention, post without mentions, or skip
    #[arg(long, default_value = "ping", value_parser = ["ping", "silent", "none"])]
    pub notify: String,
    /// Download link: [FOR,…=]URL (repeatable)
    #[arg(short, long = "file", value_name = "[FOR=]URL", required = true)]
    pub files: Vec<String>,
    /// Changelog in Markdown
    #[arg(short = 'm', long, conflicts_with = "changelog_file")]
    pub changelog: Option<String>,
    /// Read the changelog from a file; `-` reads standard input
    #[arg(long, value_name = "PATH")]
    pub changelog_file: Option<std::path::PathBuf>,
    /// Game version for the files that name none
    #[arg(long)]
    pub game_version: Option<String>,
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
    /// Most mods to show (1..=1000)
    #[arg(short = 'L', long, default_value_t = 30, value_parser = parse_mod_limit)]
    pub limit: usize,
    /// Page to show (works with --limit up to 100)
    #[arg(short, long, default_value_t = 1, value_parser = parse_limit)]
    pub page: usize,
    #[command(flatten)]
    pub json: JsonArgs,
}

fn parse_limit(text: &str) -> Result<usize, String> {
    match text.parse() {
        Ok(limit) if limit > 0 => Ok(limit),
        _ => Err("must be a number above 0".into()),
    }
}

fn parse_mod_limit(text: &str) -> Result<usize, String> {
    match text.parse() {
        Ok(limit) if (1..=MAX_MOD_LIMIT).contains(&limit) => Ok(limit),
        _ => Err(format!("must be a number between 1 and {MAX_MOD_LIMIT}")),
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
pub struct UpdateArgs {
    /// Version to install, such as 0.3.0 [default: the latest]
    pub version: Option<String>,
    /// Only check if a newer release is available
    #[arg(long, conflicts_with = "force")]
    pub check: bool,
    /// Reinstall even if already on this version
    #[arg(short, long)]
    pub force: bool,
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
