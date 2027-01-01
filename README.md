# modlist

modlist.org on the command line: browse mods, read versions and changelogs, download files and call the API.

## Install

Linux and macOS:

```bash
sh -c "$(curl -sS https://modlist.org/install.sh)"
```

Windows (PowerShell):

```powershell
irm https://modlist.org/install.ps1 | iex
```

From source with Cargo:

```bash
cargo install modlist
```

`MODLIST_VERSION` picks a version and `MODLIST_INSTALL_DIR` a directory. Run `modlist update` to update prebuilt installs, or `cargo install modlist` for Cargo installs.

## Use

```bash
modlist mod list --game adofai --sort updated
modlist search key viewer
modlist mod view quartz
modlist version list quartz --branch alpha
modlist version view quartz@2.1.1
modlist download quartz --loader melonloader
modlist org view modlist-org
modlist browse quartz
```

A mod is named by its slug or its modlist.org URL. `slug@version` picks a version; without one it is the latest of the default branch.

### Publish

```bash
modlist auth login
modlist version create quartz@2.2.0 --branch main \
  --file melonloader,windows=https://github.com/me/quartz/releases/download/v2.2.0/Quartz-ML.zip \
  --file umm=https://github.com/me/quartz/releases/download/v2.2.0/Quartz-UMM.zip \
  --changelog-file CHANGELOG.md
modlist mod create quartz@1.0.0 --name Quartz --summary "Key viewer" -g adofai -c ui \
  --file https://github.com/me/quartz/releases/download/v1.0.0/Quartz.zip \
  --beta --logo logo.png
modlist mod edit quartz --description-file README.md --translations-file translations.json
```

Both create commands default to `--notify ping` (Discord role mention). Verified developers and admins can use `--notify silent` to post without mentions or `--notify none` to skip the post.

`mod create` and `mod edit` accept `--logo PATH` (up to 1 MiB). Use `mod edit --remove-logo` to clear it. `--translations-file` replaces all translations with a JSON object such as `{"ko-KR":{"summary":"키 뷰어"}}`. Supported locales are `en-US`, `ko-KR` and `zh-CN`; each accepts `summary` and `description`. Omitted edit options leave existing fields alone.

`auth login` shows a code to approve at modlist.org/device and saves the token for 90 days. modlist.org stores links, not files: a `--file` is a download link, prefixed with what it is for (a loader, an OS or a game version). Mods and versions from creators who are not verified wait for a moderator.

In CI, set `MODLIST_TOKEN` to what `modlist auth token` prints.

### Scripts

Piped output is tab-separated, one item per line. `--json` takes the fields to print, and `--jq` filters them:

```bash
modlist mod list --json slug,downloads --jq '.[] | select(.downloads > 100) | .slug'
modlist api mods/quartz --jq '.mod.branches[].name'
```

`--json` without fields lists them. Exit codes: `0` done, `1` failed, `2` wrong usage, `4` login needed.

### Project file

A `.modlist.toml` beside a mod's source names the mod for every command run in or below that directory:

```toml
mod = "overlayer"
branch = "main"
```

```bash
modlist version view        # latest version of overlayer
modlist download @5.9.1
```

### Environment

| Variable | |
| --- | --- |
| `MODLIST_TOKEN` | Token sent to modlist.org, and only there; wins over the one `auth login` saved |
| `MODLIST_HOST` | Server to use instead of `https://modlist.org` (`http` for localhost only) |
| `MODLIST_NO_UPDATE_NOTIFIER` | Turn off periodic update notices (checked and shown at most once a day) |
| `NO_COLOR` | Turn colours off |

### Completion

```bash
modlist completion zsh > ~/.zfunc/_modlist
```

## Develop

```bash
cargo fmt && cargo clippy --all-targets -- -D warnings && cargo test
```

Tests run against a local server. Do not test downloads against modlist.org: every request counts as one.

```
src/
├── cli.rs        # Arguments
├── commands/     # One file per command group
├── api.rs        # HTTP API client
├── config.rs     # Host, saved tokens and .modlist.toml
├── model.rs      # API shapes and --json fields
├── target.rs     # slug@version, URLs and .modlist.toml
├── files.rs      # Picking a file (mirrors the server) and naming it
├── output.rs     # Terminal, tab-separated and JSON output
├── markdown.rs   # Descriptions and changelogs
├── style.rs      # Overlayer V5 palette (mirrors tokens.css in modlist-org)
├── labels.rs     # Games, categories, loaders and platforms
└── update.rs     # Self-update and periodic release notices
```

### Release

Set `version` in `Cargo.toml`, run `cargo check`, commit, then push a matching tag:

```bash
git tag v0.1.0 && git push origin v0.1.0
```

GitHub Actions builds every platform and publishes the release the install scripts download. To publish the same version on crates.io, run `cargo publish`.

## License

[GPL-3.0](LICENSE.md)
