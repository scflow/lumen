//! Explicit, read-only check for published Lumen releases.

use axum::{Json, http::StatusCode};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::time::Duration;

const LATEST: &str = "https://api.github.com/repos/scflow/lumen/releases/latest";
const RELEASES: &str = "https://github.com/scflow/lumen/releases";

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    body: Option<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Update {
    version: String,
    available: bool,
    release_url: String,
    notes: String,
}

fn describe(release: Release, current: &str) -> Option<Update> {
    let tag = release.tag_name;
    let version = Version::parse(tag.strip_prefix('v').unwrap_or(&tag)).ok()?;
    if release.draft || release.prerelease || !version.pre.is_empty() {
        return None;
    }
    Some(Update {
        version: version.to_string(),
        available: version
            .cmp_precedence(&Version::parse(current).ok()?)
            .is_gt(),
        release_url: format!("{RELEASES}/tag/{tag}"),
        notes: release.body.unwrap_or_default(),
    })
}

pub(crate) async fn latest() -> Result<Json<Update>, StatusCode> {
    let client = reqwest::Client::builder()
        .user_agent(concat!("Lumen/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let response = client
        .get(LATEST)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|_| StatusCode::BAD_GATEWAY)?;
    match response.status() {
        StatusCode::OK => {}
        StatusCode::NOT_FOUND => return Err(StatusCode::NOT_FOUND),
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => {
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        _ => return Err(StatusCode::BAD_GATEWAY),
    }
    let release = response.json().await.map_err(|_| StatusCode::BAD_GATEWAY)?;
    describe(release, lumen_core::VERSION)
        .map(Json)
        .ok_or(StatusCode::BAD_GATEWAY)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str) -> Release {
        Release {
            tag_name: tag.into(),
            draft: false,
            prerelease: false,
            body: None,
        }
    }

    #[test]
    fn compares_versions_by_precedence() {
        for (tag, current, expected) in [
            ("v0.10.0", "0.9.9", true),
            ("0.2.0", "0.2.0-rc.1", true),
            ("v0.2.0", "0.2.0", false),
            ("v0.2.0+build", "0.2.0", false),
            ("0.1.9", "0.2.0", false),
        ] {
            assert_eq!(describe(release(tag), current).unwrap().available, expected);
        }
    }

    #[test]
    fn excludes_drafts_prereleases_and_invalid_tags() {
        let mut draft = release("v0.3.0");
        draft.draft = true;
        let mut preview = release("v0.3.0");
        preview.prerelease = true;
        for r in [draft, preview, release("v0.3.0-beta"), release("../other")] {
            assert!(describe(r, "0.2.0").is_none());
        }
    }

    #[test]
    fn includes_release_notes_as_plain_text() {
        let mut r = release("v0.2.0");
        r.body = Some("New features\n- System theme".into());
        let update = describe(r, "0.1.0").unwrap();
        assert_eq!(update.release_url, format!("{RELEASES}/tag/v0.2.0"));
        assert_eq!(update.notes, "New features\n- System theme");
        assert!(
            describe(release("0.2.0"), "0.2.0")
                .unwrap()
                .notes
                .is_empty()
        );
    }
}
