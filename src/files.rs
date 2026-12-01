//! Picking a version's file and naming it on disk.

use crate::labels::{self, LOADERS, PLATFORMS};
use crate::model::File;
use crate::style::clean_line;

#[derive(Default, Clone, Copy)]
pub struct Want<'a> {
    pub loader: Option<&'a str>,
    pub platform: Option<&'a str>,
    pub game_version: Option<&'a str>,
}

/// Mirrors `pickVersionFile` in the server's `mod-platform.ts`, so both choose the same file.
pub fn pick<'a>(files: &'a [File], want: Want<'_>) -> Option<&'a File> {
    let mut best: Option<(&File, f64)> = None;
    for file in files {
        let score = score(file, want);
        if score > best.map_or(f64::NEG_INFINITY, |(_, s)| s) {
            best = Some((file, score));
        }
    }
    best.map(|(file, _)| file)
}

// Per dimension an exact match beats a file for anything, which beats one for something not asked
// about. Another loader or OS never matches; another game version is a last resort.
fn score(file: &File, want: Want<'_>) -> f64 {
    let dimension = |have: Option<&str>, want: Option<&str>, equal: bool, mismatch: f64| match (have, want) {
        (None, _) => 2.0,
        (Some(_), None) => 1.0,
        (Some(_), Some(_)) if equal => 3.0,
        _ => mismatch,
    };
    let set = |value: &'_ Option<String>| value.clone().filter(|v| !v.is_empty());
    let (loader, platform, game) = (set(&file.loader), set(&file.platform), set(&file.game_version));
    let same_game =
        game.as_deref().map(|g| g.trim().to_lowercase()) == want.game_version.map(|g| g.trim().to_lowercase());
    let prefers_melon = if want.loader.is_none() && loader.as_deref() == Some(LOADERS[0]) { 0.5 } else { 0.0 };

    (dimension(loader.as_deref(), want.loader, loader.as_deref() == want.loader, f64::NEG_INFINITY) + prefers_melon)
        * 100.0
        + dimension(game.as_deref(), want.game_version, same_game, 0.0) * 10.0
        + dimension(platform.as_deref(), want.platform, platform.as_deref() == want.platform, f64::NEG_INFINITY)
}

pub fn host_platform() -> Option<&'static str> {
    PLATFORMS.into_iter().find(|p| *p == std::env::consts::OS)
}

/// "MelonLoader · Windows · 3.4.0"
pub fn label(file: &File) -> String {
    let parts: Vec<String> = [
        file.loader.as_deref().map(labels::loader),
        file.platform.as_deref().map(labels::platform),
        file.game_version.as_deref(),
    ]
    .into_iter()
    .flatten()
    .map(clean_line)
    .filter(|part| !part.is_empty())
    .collect();
    if parts.is_empty() { "Any".to_string() } else { parts.join(" · ") }
}

/// A name the download host suggested, made safe to create in the current directory.
pub fn safe_name(raw: &str) -> Option<String> {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = base
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') { '_' } else { c })
        .collect();
    let name = name.trim().trim_start_matches('.').trim_end_matches(['.', ' ']);
    if name.is_empty() {
        return None;
    }
    let stem = name.split('.').next().unwrap_or_default().to_ascii_uppercase();
    let is_device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.ends_with(|c: char| c.is_ascii_digit()));
    Some(if is_device { format!("_{name}") } else { name.to_string() })
}

/// The file name in a `Content-Disposition` header.
pub fn disposition_name(header: &str) -> Option<String> {
    let mut plain = None;
    for part in split_params(header) {
        let Some((key, value)) = part.split_once('=') else { continue };
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "filename*" => {
                // RFC 5987: charset'language'percent-encoded
                let encoded = value.splitn(3, '\'').nth(2);
                if let Some(name) = encoded.map(percent_decode).filter(|n| !n.is_empty()) {
                    return Some(name);
                }
            }
            "filename" => plain = Some(value.trim_matches('"').replace("\\\"", "\"")),
            _ => {}
        }
    }
    plain.filter(|name| !name.is_empty())
}

fn split_params(header: &str) -> Vec<&str> {
    let mut quoted = false;
    let mut escaped = false;
    header
        .split(move |c| {
            match c {
                _ if escaped => escaped = false,
                '\\' if quoted => escaped = true,
                '"' => quoted = !quoted,
                _ => {}
            }
            c == ';' && !quoted
        })
        .collect()
}

pub fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let hex = |i: usize| bytes.get(i).and_then(|b| char::from(*b).to_digit(16));
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match (bytes[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                i += 3;
            }
            (byte, ..) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(index: usize, loader: &str, platform: &str, game: &str) -> File {
        let set = |s: &str| (!s.is_empty()).then(|| s.to_string());
        File { index, loader: set(loader), platform: set(platform), game_version: set(game) }
    }

    fn picked(files: &[File], loader: &str, platform: &str, game: &str) -> Option<usize> {
        let set = |s: &'static str| (!s.is_empty()).then_some(s);
        let leak = |s: &str| -> &'static str { Box::leak(s.to_string().into_boxed_str()) };
        let want = Want { loader: set(leak(loader)), platform: set(leak(platform)), game_version: set(leak(game)) };
        pick(files, want).map(|f| f.index)
    }

    #[test]
    fn picks_like_the_server() {
        let oses = [file(0, "", "windows", ""), file(1, "", "macos", ""), file(2, "", "linux", "")];
        assert_eq!(picked(&oses, "", "linux", ""), Some(2));
        assert_eq!(picked(&oses[..1], "", "linux", ""), None);

        let loaders = [file(0, "umm", "", ""), file(1, "melonloader", "", "")];
        assert_eq!(picked(&loaders, "", "", ""), Some(1));
        assert_eq!(picked(&loaders, "umm", "", ""), Some(0));
        assert_eq!(picked(&loaders, "bepinex", "", ""), None);

        let games = [file(0, "", "", "3.3.1"), file(1, "", "", "3.4.0")];
        assert_eq!(picked(&games, "", "", "3.4.0"), Some(1));
        assert_eq!(picked(&games, "", "", "9.9"), Some(0));
        // A file for any game version beats one for another game version
        let any = [file(0, "", "", "3.3.1"), file(1, "", "", "")];
        assert_eq!(picked(&any, "", "", "9.9"), Some(1));
    }

    #[test]
    fn names_stay_in_the_directory() {
        assert_eq!(safe_name("Quartz.zip").as_deref(), Some("Quartz.zip"));
        assert_eq!(safe_name("../../etc/passwd").as_deref(), Some("passwd"));
        assert_eq!(safe_name("..\\..\\evil.dll").as_deref(), Some("evil.dll"));
        assert_eq!(safe_name(".bashrc").as_deref(), Some("bashrc"));
        assert_eq!(safe_name("C:evil?.dll").as_deref(), Some("C_evil_.dll"));
        assert_eq!(safe_name("nul.txt").as_deref(), Some("_nul.txt"));
        assert_eq!(safe_name("a\u{1b}[2Jb.zip").as_deref(), Some("a[2Jb.zip"));
        assert_eq!(safe_name(".."), None);
        assert_eq!(safe_name("dir/"), None);
    }

    #[test]
    fn content_disposition() {
        assert_eq!(disposition_name("attachment; filename=Quartz.zip").as_deref(), Some("Quartz.zip"));
        assert_eq!(disposition_name("attachment; filename=\"a; b.zip\"").as_deref(), Some("a; b.zip"));
        assert_eq!(
            disposition_name("attachment; filename=x.zip; filename*=UTF-8''%C3%A9.zip").as_deref(),
            Some("é.zip")
        );
        assert_eq!(disposition_name("inline"), None);
    }
}
