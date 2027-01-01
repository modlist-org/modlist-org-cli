mod api;
mod cli;
mod commands;
mod config;
mod files;
mod labels;
mod markdown;
mod model;
mod output;
mod style;
mod target;
mod update;

use std::process::ExitCode;

use anyhow::Result;
use clap::{CommandFactory, Parser};
use reqwest::StatusCode;

use api::{Api, ApiError};
use cli::{AuthCommand, BranchCommand, Cli, Command, ModCommand, OrgCommand, VersionCommand};
use style::{Tone, bold_tone};

// Same as gh
const EXIT_ERROR: u8 = 1;
const EXIT_LOGIN_NEEDED: u8 = 4;

fn main() -> ExitCode {
    let cli = Cli::parse();
    let notifier = update::Notifier::start(&cli.command);
    match run(cli) {
        Ok(()) => {
            notifier.finish();
            ExitCode::SUCCESS
        }
        Err(error) => {
            output::note(&format!("{} {error:#}", bold_tone(Tone::Danger, "error:")));
            let login_needed = error.downcast_ref::<ApiError>().is_some_and(|e| e.status == StatusCode::UNAUTHORIZED);
            ExitCode::from(if login_needed { EXIT_LOGIN_NEEDED } else { EXIT_ERROR })
        }
    }
}

fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Command::Mod(ModCommand::List(args)) | Command::Search(args) => commands::mods::list(&Api::new()?, &args),
        Command::Mod(ModCommand::View(args)) => commands::mods::view(&Api::new()?, &args),
        Command::Mod(ModCommand::Create(args)) => commands::mods::create(&Api::new()?, &args),
        Command::Mod(ModCommand::Edit(args)) => commands::mods::edit(&Api::new()?, &args),
        Command::Version(VersionCommand::Create(args)) => commands::versions::create(&Api::new()?, &args),
        Command::Auth(AuthCommand::Login) => commands::auth::login(&Api::new()?),
        Command::Auth(AuthCommand::Logout) => commands::auth::logout(&Api::new()?),
        Command::Auth(AuthCommand::Status) => commands::auth::status(&Api::new()?),
        Command::Auth(AuthCommand::Token) => commands::auth::token(&Api::new()?),
        Command::Version(VersionCommand::List(args)) => commands::versions::list(&Api::new()?, &args),
        Command::Version(VersionCommand::View(args)) => commands::versions::view(&Api::new()?, &args),
        Command::Version(VersionCommand::Download(args)) | Command::Download(args) => {
            commands::download::download(&Api::new()?, &args)
        }
        Command::Branch(BranchCommand::List(args)) => commands::branches::list(&Api::new()?, &args),
        Command::Branch(BranchCommand::Create(args)) => commands::branches::create(&Api::new()?, &args),
        Command::Branch(BranchCommand::Edit(args)) => commands::branches::edit(&Api::new()?, &args),
        Command::Branch(BranchCommand::Delete(args)) => commands::branches::delete(&Api::new()?, &args),
        Command::Org(OrgCommand::List(args)) => commands::orgs::list(&Api::new()?, &args),
        Command::Org(OrgCommand::View(args)) => commands::orgs::view(&Api::new()?, &args),
        Command::Browse(args) => commands::browse::browse(&Api::new()?, &args),
        Command::Api(args) => commands::api::request(&Api::new()?, &args),
        Command::Update(args) => commands::update::update(&args),
        Command::Completion { shell } => {
            let mut script = Vec::new();
            clap_complete::generate(shell, &mut Cli::command(), "modlist", &mut script);
            output::print_bytes(&script)
        }
    }
}
