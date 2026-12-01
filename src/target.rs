//! Which mod, and which version of it, a command is about.

use anyhow::{Context, Result, bail};

use crate::cli::BranchArgs;
use crate::config::{self, Project};
use crate::model::{Mod, Version};
use crate::style::clean_line;

#[derive(Debug, PartialEq)]
pub struct Target {
    pub slug: String,
    pub version: Option<String>,
    /// The project's branch, when the mod came from the project file
    pub branch: Option<String>,
}

impl Target {
    /// From `slug`, `slug@version`, `@version` or a URL; the project file fills in what is missing.
    pub fn resolve(input: Option<&str>) -> Result<Self> {
        Self::resolve_in(input, config::project)
    }

    fn resolve_in(input: Option<&str>, project: impl FnOnce() -> Result<Project>) -> Result<Self> {
        let (name, version) = match input.unwrap_or_default().split_once('@') {
            Some((name, version)) => (name, Some(version.trim().to_string()).filter(|v| !v.is_empty())),
            None => (input.unwrap_or_default(), None),
        };
        let name = slug_of(name, "mods");
        if !name.is_empty() {
            return Ok(Self { slug: name.to_lowercase(), version, branch: None });
        }
        let project = project()?;
        let slug = project
            .slug
            .filter(|s| !s.trim().is_empty())
            .context("Which mod? Pass its slug, or set `mod` in .modlist.toml.")?;
        Ok(Self { slug: slug.trim().to_lowercase(), version, branch: project.branch })
    }

    /// The branch id asked for, if any was.
    pub fn branch_id<'a>(&self, item: &'a Mod, args: &BranchArgs) -> Result<Option<&'a str>> {
        if args.beta {
            return item.beta_branch_id.as_deref().map(Some).context("This mod has no beta branch.");
        }
        let Some(name) = args.branch.as_deref().or(self.branch.as_deref()) else { return Ok(None) };
        let branch = item
            .branches
            .iter()
            .find(|b| b.id == name)
            .or_else(|| item.branches.iter().find(|b| b.name.eq_ignore_ascii_case(name)));
        match branch {
            Some(branch) => Ok(Some(&branch.id)),
            None => {
                let names: Vec<String> = item.branches.iter().map(|b| clean_line(&b.name)).collect();
                bail!("Branch \"{name}\" not found. Branches: {}", names.join(", "))
            }
        }
    }

    /// The version asked for, or else the latest.
    pub fn version<'a>(&self, item: &'a Mod, args: &BranchArgs) -> Result<&'a Version> {
        let branch = self.branch_id(item, args)?;
        let Some(wanted) = &self.version else {
            return item.latest(branch).context("No approved version available.");
        };
        // Numbers are unique per branch only, so the default branch goes first
        let same = |v: &&Version| plain_number(&v.version) == plain_number(wanted);
        let mut matches = item.versions.iter().filter(same);
        let found = match branch {
            Some(id) => matches.find(|v| v.branch_id == id),
            None => item
                .versions
                .iter()
                .filter(same)
                .find(|v| v.branch_id == item.default_branch_id)
                .or_else(|| matches.next()),
        };
        found.with_context(|| format!("Version \"{wanted}\" not found."))
    }
}

// Same rule as the server's normalizeVersionString
fn plain_number(version: &str) -> &str {
    let version = version.trim();
    version.strip_prefix(['v', 'V']).unwrap_or(version)
}

/// The slug in a site URL's `/{section}/{slug}`, or the text itself.
pub fn slug_of<'a>(text: &'a str, section: &str) -> &'a str {
    let text = text.trim();
    if !text.contains("://") {
        return text;
    }
    let mut parts = text.split(['/', '?', '#']).skip_while(|part| *part != section);
    parts.next();
    parts.next().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(input: &str) -> Option<Target> {
        let project = || Ok(Project { slug: Some("Mine".into()), branch: Some("beta".into()) });
        Target::resolve_in((!input.is_empty()).then_some(input), project).ok()
    }

    fn target(slug: &str, version: Option<&str>, branch: Option<&str>) -> Option<Target> {
        Some(Target { slug: slug.into(), version: version.map(Into::into), branch: branch.map(Into::into) })
    }

    #[test]
    fn targets() {
        assert_eq!(resolve("Quartz"), target("quartz", None, None));
        assert_eq!(resolve("quartz@2.1.1"), target("quartz", Some("2.1.1"), None));
        assert_eq!(resolve("https://modlist.org/mods/quartz?x=1"), target("quartz", None, None));
        assert_eq!(resolve("@1.0"), target("mine", Some("1.0"), Some("beta")));
        assert_eq!(resolve(""), target("mine", None, Some("beta")));
        assert!(Target::resolve_in(None, || Ok(Project::default())).is_err());
    }

    #[test]
    fn versions_by_number() {
        let version = |v: &str, branch: &str| Version {
            version: v.into(),
            branch_id: branch.into(),
            is_approved: true,
            ..Version::default()
        };
        let item = Mod {
            default_branch_id: "m".into(),
            versions: vec![version("1.0", "b"), version("v1.0", "m"), version("2.0", "b")],
            ..Mod::default()
        };
        let any = BranchArgs { branch: None, beta: false };
        let find = |v: &str| target("x", Some(v), None).unwrap().version(&item, &any).map(|v| v.branch_id.clone()).ok();
        assert_eq!(find("1.0").as_deref(), Some("m"));
        assert_eq!(find("2.0").as_deref(), Some("b"));
        assert_eq!(find("3.0"), None);
    }
}
