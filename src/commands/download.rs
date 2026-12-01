use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use reqwest::blocking::Response;
use reqwest::{Url, header};

use crate::api::Api;
use crate::cli::DownloadArgs;
use crate::commands::mods::numbered;
use crate::files::{self, Want};
use crate::model::{File, Version};
use crate::output::note;
use crate::style::{Tone, bold, clean_line, muted, tone};
use crate::target::Target;

pub fn download(api: &Api, args: &DownloadArgs) -> Result<()> {
    let target = Target::resolve(args.target.as_deref())?;
    let item = api.mod_detail(&target.slug)?.item;
    let version = target.version(&item, &args.branch)?;
    if !version.is_approved {
        bail!("{} is not approved yet, so it cannot be downloaded.", numbered(&version.version));
    }
    let file = choose(version, args)?;

    let to_stdout = args.output.as_deref() == Some(Path::new("-"));
    if let Some(path) = args.output.as_deref().filter(|_| !to_stdout) {
        // The server counts downloads; refuse before asking it for one
        refuse_existing(path, args.clobber)?;
    }

    let about = format!("{} {}", clean_line(&item.name), numbered(&version.version));
    note(&format!(
        "{} {}",
        bold(&about),
        muted(&format!("{} · {}", clean_line(item.branch_name(version)), files::label(file)))
    ));

    let link = api.download_location(&item.slug, &version.version, &version.branch_id, file.index)?;
    let response = api.fetch_file(&link)?;
    refuse_web_page(&response)?;

    if to_stdout {
        return copy(response, &mut io::stdout().lock());
    }
    let path = match &args.output {
        Some(path) => path.clone(),
        None => {
            let fallback = format!("{}-{}", item.slug, version.version);
            args.dir.join(
                file_name(&response, &link).or_else(|| files::safe_name(&fallback)).unwrap_or_else(|| "mod".into()),
            )
        }
    };
    refuse_existing(&path, args.clobber)?;
    save(response, &path, args.clobber)?;
    note(&format!(
        "{} Downloaded {}",
        tone(Tone::Success, "✓"),
        bold(&path.strip_prefix(".").unwrap_or(&path).display().to_string())
    ));
    Ok(())
}

fn choose<'a>(version: &'a Version, args: &DownloadArgs) -> Result<&'a File> {
    if version.files.is_empty() {
        bail!("No approved download available.");
    }
    let found = match args.file {
        Some(index) => version.files.iter().find(|f| f.index == index),
        None => {
            let want = Want {
                loader: args.loader.as_deref(),
                platform: args.platform.as_deref().or_else(|| files::host_platform()),
                game_version: args.game_version.as_deref(),
            };
            files::pick(&version.files, want).or_else(|| proton_file(version, want, args))
        }
    };
    found.ok_or_else(|| {
        let list: String = version.files.iter().map(|f| format!("\n  {}  {}", f.index, files::label(f))).collect();
        anyhow!("No file matches. Pick one with --file:{list}")
    })
}

// Games without a Linux build run on Proton, which loads the Windows files
fn proton_file<'a>(version: &'a Version, want: Want<'_>, args: &DownloadArgs) -> Option<&'a File> {
    if args.platform.is_some() || want.platform != Some("linux") {
        return None;
    }
    let file = files::pick(&version.files, Want { platform: Some("windows"), ..want })?;
    note(&muted("No Linux file; taking the Windows one (for Proton)."));
    Some(file)
}

fn refuse_existing(path: &Path, clobber: bool) -> Result<()> {
    if !clobber && path.symlink_metadata().is_ok() {
        bail!("{} already exists (use --clobber to overwrite).", path.display());
    }
    Ok(())
}

// Links to a file host's landing page are the usual mistake
fn refuse_web_page(response: &Response) -> Result<()> {
    let is_page =
        header_text(response, header::CONTENT_TYPE).is_some_and(|t| t.to_ascii_lowercase().starts_with("text/html"));
    if is_page && header_text(response, header::CONTENT_DISPOSITION).is_none() {
        bail!("The download link opens a web page, not a file: {}", response.url());
    }
    Ok(())
}

fn file_name(response: &Response, link: &Url) -> Option<String> {
    let from_path = |url: &Url| {
        let last = url.path_segments()?.next_back()?.to_string();
        files::safe_name(&files::percent_decode(&last))
    };
    header_text(response, header::CONTENT_DISPOSITION)
        .and_then(|value| files::disposition_name(&value))
        .and_then(|name| files::safe_name(&name))
        // The link the author gave names the file; a redirect often ends at an opaque id
        .or_else(|| from_path(link).filter(|name| name.contains('.')))
        .or_else(|| from_path(response.url()))
}

fn header_text(response: &Response, name: header::HeaderName) -> Option<String> {
    response.headers().get(name).map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned())
}

/// Write beside the destination first, so a broken download never looks like a finished one.
fn save(response: Response, path: &Path, clobber: bool) -> Result<()> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    std::fs::create_dir_all(&dir).with_context(|| format!("Cannot create {}", dir.display()))?;
    let mut builder = tempfile::Builder::new();
    builder.prefix(".modlist-").suffix(".part");
    // Temporary files are private by default; a download should get the usual permissions
    #[cfg(unix)]
    builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
    let mut part = builder.tempfile_in(&dir).with_context(|| format!("Cannot write in {}", dir.display()))?;
    copy(response, part.as_file_mut())?;
    let saved = if clobber { part.persist(path) } else { part.persist_noclobber(path) };
    saved.map_err(|e| e.error).with_context(|| format!("Cannot write {}", path.display()))?;
    Ok(())
}

fn copy(mut response: Response, to: &mut impl Write) -> Result<()> {
    let expected = response.content_length();
    let mut buffer = vec![0; 64 * 1024];
    let mut received = 0u64;
    loop {
        let n = response.read(&mut buffer).context("The download was interrupted")?;
        if n == 0 {
            break;
        }
        to.write_all(&buffer[..n]).context("Cannot write the download")?;
        received += n as u64;
    }
    if expected.is_some_and(|expected| expected != received) {
        bail!("The download was interrupted");
    }
    to.flush().context("Cannot write the download")
}
