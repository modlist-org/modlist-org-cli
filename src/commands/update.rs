use std::fs;
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result, bail};

use crate::cli::UpdateArgs;
use crate::config;
use crate::output::{note, print};
use crate::style::{Tone, bold, bold_tone, muted, tone};
use crate::update::{self, CURRENT_VERSION};

pub fn update(args: &UpdateArgs) -> Result<()> {
    if !args.check && !args.force && update::is_cargo_managed() {
        let version = args.version.as_deref().map(update::normalize_version).transpose()?;
        let cmd = update::cargo_install_command(version.as_deref());
        bail!(
            "This modlist binary is managed by Cargo. Update it with `{cmd}`, or pass `--force` to replace it with a prebuilt release."
        );
    }

    let repo = config::update_repo_url()?;
    let (target_version, pinned) = match args.version.as_deref() {
        Some(raw) => (update::normalize_version(raw)?, true),
        None => {
            let latest = update::fetch_latest_version(&repo, Duration::from_secs(10), Duration::from_secs(30))?
                .context("No published release was found.")?;
            update::record_latest(Some(&latest));
            (latest, false)
        }
    };

    if args.check {
        if update::is_newer(CURRENT_VERSION, &target_version) || (pinned && target_version != CURRENT_VERSION) {
            let page = update::release_page_url(&repo, &target_version);
            return print(&format!("{}\n", update::format_notice(CURRENT_VERSION, &target_version, &page)));
        }
        return print(&format!("{} is up to date.\n", bold(&format!("modlist v{CURRENT_VERSION}"))));
    }

    if !args.force {
        if !pinned && !update::is_newer(CURRENT_VERSION, &target_version) {
            note(&format!("{} is already up to date.", bold(&format!("modlist v{CURRENT_VERSION}"))));
            return Ok(());
        }
        if pinned && target_version == CURRENT_VERSION {
            note(&format!("{} is already installed.", bold(&format!("modlist v{CURRENT_VERSION}"))));
            return Ok(());
        }
    }

    let target = update::release_target()?;
    let (archive, binary) = update::archive_and_binary(target);

    let exe = std::env::current_exe().context("Cannot locate the modlist binary")?;
    let exe = fs::canonicalize(&exe).unwrap_or(exe);
    let exe_dir = exe.parent().context("Cannot locate the modlist directory")?;

    let work = tempfile::Builder::new().prefix(".modlist-update.").tempdir_in(exe_dir).with_context(|| {
        format!(
            "Cannot write in {}. If modlist was installed by a package manager, update it with that instead",
            exe_dir.display()
        )
    })?;

    note(&format!("Downloading {} {}...", bold(&format!("modlist v{target_version}")), muted(&format!("({target})"))));

    let sums_client = update::download_client(&repo, Some(Duration::from_secs(30)))?;
    let sums_url = update::release_asset_url(&repo, &target_version, "SHA256SUMS");
    let sums = update::fetch_text(&sums_client, &sums_url)?;
    let expected = update::find_checksum(&sums, &archive)?;

    let archive_client = update::download_client(&repo, None)?;
    let archive_url = update::release_asset_url(&repo, &target_version, &archive);
    let archive_path = work.path().join(&archive);
    let actual = update::download_and_hash(&archive_client, &archive_url, &archive_path)?;
    if actual != expected {
        bail!("The download is damaged (checksum mismatch).");
    }

    let staged = work.path().join(binary);
    update::extract_binary(&archive_path, &archive, binary, &staged)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&staged, fs::Permissions::from_mode(0o755))
            .with_context(|| format!("Cannot set permissions on {}", staged.display()))?;
    }

    let check = Command::new(&staged).arg("--version").output();
    if !matches!(check, Ok(out) if out.status.success()) {
        bail!("The downloaded modlist does not run on this system.");
    }

    self_replace::self_replace(&staged).context("Cannot replace the modlist binary")?;
    drop(work);

    if !pinned {
        update::record_latest(Some(&target_version));
    }

    if target_version == CURRENT_VERSION {
        note(&format!("{} Reinstalled {}", tone(Tone::Success, "✓"), bold(&format!("modlist v{target_version}"))));
    } else {
        note(&format!(
            "{} Updated modlist {} → {}",
            tone(Tone::Success, "✓"),
            muted(&format!("v{CURRENT_VERSION}")),
            bold_tone(Tone::Success, &format!("v{target_version}"))
        ));
    }
    Ok(())
}
