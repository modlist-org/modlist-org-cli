//! What the API sends, and the JSON `--json` shows for it.
//!
//! The API still speaks in its MongoDB shape (`_id`, `authorId`); `--json` has its own stable names.
//! Fields default so that an older CLI keeps working when the server changes.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct ModPage {
    pub mods: Vec<Mod>,
    pub pagination: Pagination,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Pagination {
    pub page: usize,
    pub limit: usize,
    pub total: usize,
    pub total_pages: usize,
}

#[derive(Deserialize)]
pub struct ModDetail {
    #[serde(rename = "mod")]
    pub item: Mod,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Mod {
    #[serde(rename = "_id")]
    pub id: String,
    pub name: String,
    pub slug: String,
    pub summary: String,
    pub description: String,
    pub games: Vec<String>,
    pub categories: Vec<String>,
    #[serde(rename = "authorId")]
    pub author: Option<User>,
    pub organization: Option<OrgRef>,
    #[serde(rename = "collaboratorIds")]
    pub collaborators: Vec<User>,
    pub is_approved: bool,
    pub is_featured: bool,
    pub rejection_reason: String,
    pub source_url: String,
    pub community_url: String,
    pub downloads: u64,
    pub branches: Vec<Branch>,
    pub default_branch_id: String,
    pub beta_branch_id: Option<String>,
    pub versions: Vec<Version>,
    pub latest_version: Option<Version>,
    pub dependencies: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct User {
    #[serde(rename = "_id")]
    pub id: String,
    pub username: String,
    pub global_name: Option<String>,
    pub is_verified_developer: bool,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct OrgRef {
    pub name: String,
    pub slug: String,
    pub member_ids: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Branch {
    #[serde(rename = "_id")]
    pub id: String,
    pub name: String,
    pub description: String,
    pub is_default: bool,
    pub is_beta: bool,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Version {
    #[serde(rename = "_id")]
    pub id: String,
    pub branch_id: String,
    pub version: String,
    pub changelog: String,
    pub is_approved: bool,
    pub is_beta: bool,
    pub rejection_reason: String,
    pub submitted_by: Option<User>,
    pub created_at: String,
    pub files: Vec<File>,
}

/// A downloadable file. An unset dimension works for any loader, OS or game version.
#[derive(Deserialize, Serialize, Default, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct File {
    pub index: usize,
    pub loader: Option<String>,
    pub platform: Option<String>,
    pub game_version: Option<String>,
}

#[derive(Deserialize)]
pub struct OrgList {
    pub organizations: Vec<OrgSummary>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct OrgSummary {
    #[serde(rename = "_id")]
    pub id: String,
    pub name: String,
    pub slug: String,
    pub description: String,
    pub mod_count: u64,
    pub member_count: u64,
}

#[derive(Deserialize)]
pub struct OrgDetail {
    pub organization: Org,
    #[serde(default)]
    pub mods: Vec<Mod>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct Org {
    #[serde(rename = "_id")]
    pub id: String,
    pub name: String,
    pub slug: String,
    pub description: String,
    pub created_at: String,
    pub members: Vec<OrgMember>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct OrgMember {
    pub user: User,
    pub role: String,
    pub status: String,
}

/// Something `--json` can show: every field it has, in order.
pub trait Json {
    const FIELDS: &'static [&'static str];
    fn json(&self) -> Value;
}

impl User {
    pub fn display_name(&self) -> &str {
        self.global_name.as_deref().filter(|n| !n.is_empty()).unwrap_or(&self.username)
    }

    fn json(&self) -> Value {
        json!({ "id": self.id, "username": self.username, "name": self.display_name(), "verified": self.is_verified_developer })
    }
}

impl Mod {
    /// Names shown beside the mod. An organization is credited instead of its members.
    pub fn credits(&self) -> Vec<&str> {
        let mut names = Vec::new();
        match &self.organization {
            Some(org) => names.push(org.name.as_str()),
            None => names.extend(self.author.iter().map(User::display_name)),
        }
        let members = self.organization.as_ref().map_or(&[][..], |org| &org.member_ids);
        names.extend(self.collaborators.iter().filter(|c| !members.contains(&c.id)).map(User::display_name));
        names
    }

    pub fn is_verified(&self) -> bool {
        self.organization.is_none() && self.author.as_ref().is_some_and(|a| a.is_verified_developer)
    }

    pub fn branch(&self, id: &str) -> Option<&Branch> {
        self.branches.iter().find(|b| b.id == id)
    }

    pub fn branch_name(&self, version: &Version) -> &str {
        self.branch(&version.branch_id).map_or("", |b| &b.name)
    }

    /// Newest approved version: of the branch, or else of the default branch, or else of any.
    pub fn latest(&self, branch_id: Option<&str>) -> Option<&Version> {
        let newest = |id: &str| self.versions.iter().find(|v| v.is_approved && v.branch_id == id);
        match branch_id {
            Some(id) => newest(id),
            None => newest(&self.default_branch_id)
                .or_else(|| self.versions.iter().find(|v| v.is_approved))
                .or(self.latest_version.as_ref()),
        }
    }

    pub fn version_json(&self, version: &Version) -> Value {
        json!({
            "id": version.id,
            "version": version.version,
            "branch": self.branch_name(version),
            "beta": version.is_beta,
            "approved": version.is_approved,
            "rejectionReason": version.rejection_reason,
            "changelog": version.changelog,
            "files": version.files,
            "submittedBy": version.submitted_by.as_ref().map(User::json),
            "createdAt": version.created_at,
        })
    }
}

pub const VERSION_FIELDS: &[&str] = &[
    "id",
    "version",
    "branch",
    "beta",
    "approved",
    "rejectionReason",
    "changelog",
    "files",
    "submittedBy",
    "createdAt",
];

impl Json for Mod {
    const FIELDS: &'static [&'static str] = &[
        "id",
        "name",
        "slug",
        "summary",
        "description",
        "games",
        "categories",
        "author",
        "organization",
        "collaborators",
        "approved",
        "featured",
        "rejectionReason",
        "sourceUrl",
        "communityUrl",
        "downloads",
        "branches",
        "versions",
        "latestVersion",
        "dependencies",
        "createdAt",
        "updatedAt",
    ];

    fn json(&self) -> Value {
        let branches: Vec<Value> = self
            .branches
            .iter()
            .map(|b| json!({ "id": b.id, "name": b.name, "description": b.description, "default": b.is_default, "beta": b.is_beta }))
            .collect();
        json!({
            "id": self.id,
            "name": self.name,
            "slug": self.slug,
            "summary": self.summary,
            "description": self.description,
            "games": self.games,
            "categories": self.categories,
            "author": self.author.as_ref().map(User::json),
            "organization": self.organization.as_ref().map(|o| json!({ "name": o.name, "slug": o.slug })),
            "collaborators": self.collaborators.iter().map(User::json).collect::<Vec<_>>(),
            "approved": self.is_approved,
            "featured": self.is_featured,
            "rejectionReason": self.rejection_reason,
            "sourceUrl": self.source_url,
            "communityUrl": self.community_url,
            "downloads": self.downloads,
            "branches": branches,
            "versions": self.versions.iter().map(|v| self.version_json(v)).collect::<Vec<_>>(),
            "latestVersion": self.latest(None).map(|v| self.version_json(v)),
            "dependencies": self.dependencies,
            "createdAt": self.created_at,
            "updatedAt": self.updated_at,
        })
    }
}

impl Json for OrgSummary {
    const FIELDS: &'static [&'static str] = &["id", "name", "slug", "description", "modCount", "memberCount"];

    fn json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "slug": self.slug,
            "description": self.description,
            "modCount": self.mod_count,
            "memberCount": self.member_count,
        })
    }
}

impl Json for OrgDetail {
    const FIELDS: &'static [&'static str] = &["id", "name", "slug", "description", "members", "mods", "createdAt"];

    fn json(&self) -> Value {
        let org = &self.organization;
        let members: Vec<Value> =
            org.members.iter().map(|m| json!({ "user": m.user.json(), "role": m.role, "status": m.status })).collect();
        let mods: Vec<Value> = self
            .mods
            .iter()
            .map(|m| json!({ "name": m.name, "slug": m.slug, "downloads": m.downloads, "version": m.latest(None).map(|v| &v.version) }))
            .collect();
        json!({
            "id": org.id,
            "name": org.name,
            "slug": org.slug,
            "description": org.description,
            "members": members,
            "mods": mods,
            "createdAt": org.created_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_fields_match_what_is_listed() {
        let keys = |value: Value| value.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(keys(Mod::default().json()), Mod::FIELDS);
        assert_eq!(keys(OrgSummary::default().json()), OrgSummary::FIELDS);
        assert_eq!(keys(OrgDetail { organization: Org::default(), mods: vec![] }.json()), OrgDetail::FIELDS);
        assert_eq!(keys(Mod::default().version_json(&Version::default())), VERSION_FIELDS);
    }

    #[test]
    fn organizations_are_credited_instead_of_members() {
        let user = |id: &str| User { id: id.into(), username: id.into(), ..User::default() };
        let mut item =
            Mod { author: Some(user("author")), collaborators: vec![user("in"), user("out")], ..Mod::default() };
        assert_eq!(item.credits(), ["author", "in", "out"]);
        item.organization = Some(OrgRef { name: "Org".into(), member_ids: vec!["in".into()], ..OrgRef::default() });
        assert_eq!(item.credits(), ["Org", "out"]);
    }

    #[test]
    fn latest_prefers_the_default_branch() {
        let version = |v: &str, branch: &str, is_approved| Version {
            version: v.into(),
            branch_id: branch.into(),
            is_approved,
            ..Version::default()
        };
        let mut item = Mod {
            default_branch_id: "main".into(),
            versions: vec![version("3", "main", false), version("2b", "beta", true), version("1", "main", true)],
            ..Mod::default()
        };
        assert_eq!(item.latest(None).unwrap().version, "1");
        assert_eq!(item.latest(Some("beta")).unwrap().version, "2b");
        assert!(item.latest(Some("none")).is_none());
        item.default_branch_id = "empty".into();
        assert_eq!(item.latest(None).unwrap().version, "2b");
    }
}
