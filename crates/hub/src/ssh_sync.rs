//! A live view of the service account's SSH aliases. Keep it separate from
//! SQLite hosts so removing a config entry never deletes a user's records.
use crate::{AppState, ssh_config};
use chrono::Utc;
use lumen_core::{HostMode, HostRecord, SshConfigCandidate};
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::RwLock;

pub(crate) const ID_PREFIX: &str = "ssh-config-";

pub(crate) fn enabled() -> bool {
    matches!(
        std::env::var("LUMEN_SSH_AUTO_SYNC").as_deref(),
        Ok("1" | "true")
    )
}

pub(crate) fn skip_reason(alias: &str, user: Option<&str>) -> Option<String> {
    if alias.eq_ignore_ascii_case("local") || user == Some("git") {
        return Some("Git / local alias".into());
    }
    if alias.is_empty()
        || !alias
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Some("Unsupported SSH alias".into());
    }
    None
}

// OpenSSH's %C does not include IdentityFile. Scope socket rotation to
// individual aliases so adding one machine leaves other sessions intact.
static REVISIONS: RwLock<BTreeMap<String, u64>> = RwLock::new(BTreeMap::new());

#[cfg(any(unix, test))]
pub(crate) fn revision(alias: &str) -> u64 {
    REVISIONS
        .read()
        .unwrap()
        .get(alias)
        .copied()
        .unwrap_or_default()
}

#[derive(Default)]
pub(crate) struct SshSync {
    hosts: RwLock<BTreeMap<String, HostRecord>>,
}

impl AppState {
    pub(crate) fn list_hosts(&self) -> anyhow::Result<Vec<HostRecord>> {
        let mut hosts = self.storage.list_hosts()?;
        if let Some(sync) = &self.ssh_sync {
            hosts.extend(sync.hosts.read().unwrap().values().cloned());
        }
        Ok(hosts)
    }

    pub(crate) fn synced(&self, id: &str) -> bool {
        self.ssh_sync
            .as_ref()
            .is_some_and(|sync| sync.hosts.read().unwrap().contains_key(id))
    }
}

impl SshSync {
    pub(crate) fn display_name(&self, id: &str) -> Option<String> {
        self.hosts
            .read()
            .unwrap()
            .get(id)
            .map(|host| host.name.clone())
    }

    pub(crate) fn refresh(&self, manual: &[HostRecord]) -> (Vec<String>, Vec<HostRecord>) {
        let discovery = ssh_config::discover_ssh_config(manual);
        self.reconcile(manual, discovery.entries)
    }

    fn reconcile(
        &self,
        manual: &[HostRecord],
        entries: Vec<SshConfigCandidate>,
    ) -> (Vec<String>, Vec<HostRecord>) {
        let mut previous = self.hosts.write().unwrap();
        let mut wanted = BTreeMap::new();
        let mut added = Vec::new();
        let mut revisions = BTreeMap::new();
        let mut old = REVISIONS.write().unwrap();
        // A jump host may itself be an alias. Re-evaluate jump routes on
        // topology changes, even if their own ProxyJump line did not change.
        let mut routes = DefaultHasher::new();
        for entry in &entries {
            (
                &entry.alias,
                &entry.hostname,
                entry.port,
                &entry.user,
                &entry.identity_file,
                &entry.proxy_jump,
            )
                .hash(&mut routes);
        }
        for entry in entries {
            let alias = &entry.alias;
            if entry.already_added || entry.skip_reason.is_some() {
                continue;
            }
            // Keep punctuation distinct (db-1 and db.1) and IDs stable across restarts.
            let id = format!("{ID_PREFIX}{}", alias.to_ascii_lowercase());
            if wanted.contains_key(&id) || manual.iter().any(|h| h.id == id) {
                continue;
            }
            let mut revision = DefaultHasher::new();
            (
                &entry.alias,
                &entry.hostname,
                &entry.port,
                &entry.user,
                &entry.identity_file,
                &entry.proxy_jump,
            )
                .hash(&mut revision);
            if entry.proxy_jump.is_some() {
                routes.finish().hash(&mut revision);
            }
            let revision = revision.finish();
            revisions.insert(alias.clone(), revision);
            let record = HostRecord {
                id: id.clone(),
                name: alias.clone(),
                mode: HostMode::Ssh,
                address: Some(alias.clone()),
                ssh_key_path: None,
                os_family: None,
                tags: Vec::new(),
                created_at: previous
                    .get(&id)
                    .map_or_else(|| Utc::now().timestamp(), |h| h.created_at),
            };
            if !previous.contains_key(&id) || old.get(alias) != Some(&revision) {
                added.push(record.clone());
            }
            wanted.insert(id, record);
        }
        let removed = previous
            .keys()
            .filter(|id| !wanted.contains_key(*id))
            .cloned()
            .collect();
        *previous = wanted;
        *old = revisions;
        (removed, added)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn follows_includes_and_preserves_manual_hosts() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("lumen-config-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join("config.d"))?;
        let path = dir.join("config");
        let inc = dir.join("config.d/lan.conf");
        fs::write(
            &path,
            "Include config.d/*.conf\nHost *\n User ubuntu\nHost github.com\nHost -V\nHost loop\n HostName 127.0.0.2\nHost other\n HostName 10.1.2.3\n",
        )?;
        fs::write(
            &inc,
            "Host NAS\n HostName 10.1.2.4\n Port 2222\n IdentityFile ~/.ssh/test\nHost db-1 db.1\n",
        )?;
        let manual = vec![HostRecord {
            id: "test".into(),
            name: "Existing".into(),
            mode: HostMode::Ssh,
            address: Some("ubuntu@10.1.2.3:22".into()),
            ssh_key_path: None,
            os_family: None,
            tags: vec![],
            created_at: 123,
        }];
        let sync = SshSync::default();
        let refresh = || sync.reconcile(&manual, ssh_config::discover_at(&path, &manual).entries);
        let (removed, added) = refresh();
        assert!(removed.is_empty());
        assert_eq!(added.len(), 3);
        assert_eq!(added[0].address.as_deref(), Some("NAS"));
        assert_eq!(sync.display_name("ssh-config-nas").as_deref(), Some("NAS"));
        assert!(added[0].ssh_key_path.is_none());
        assert_ne!(added[1].id, added[2].id);
        let (removed, added) = refresh();
        assert!(removed.is_empty() && added.is_empty());
        let old = revision("NAS");
        let db = revision("db-1");
        fs::write(
            &inc,
            "Host NAS\n HostName 10.1.2.5\n Port 2200\nHost db-1 db.1\n",
        )?;
        let (removed, added) = refresh();
        assert!(removed.is_empty());
        assert_eq!(added.len(), 1);
        assert_eq!(added[0].name, "NAS");
        assert_ne!(revision("NAS"), old);
        assert_eq!(revision("db-1"), db);
        fs::write(&inc, "Host nas\nHost test\n")?;
        let (removed, added) = refresh();
        assert_eq!(removed.len(), 2);
        assert_eq!(added.len(), 1);
        assert_eq!(added[0].id, "ssh-config-nas");
        fs::remove_file(&inc)?;
        assert_eq!(refresh().0, vec!["ssh-config-nas"]);
        assert!(sync.hosts.read().unwrap().is_empty());
        assert_eq!(manual[0].created_at, 123);
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
