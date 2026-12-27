//! Parser for `~/.ssh/config` (supporting `Include`, `Host`, `HostName`, `User`,
//! `Port`, `IdentityFile`, and `ProxyJump`) for zero-friction homelab host discovery.

use lumen_core::{HostRecord, SshConfigCandidate, SshConfigDiscovery};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const IGNORED_DOMAINS: &[&str] = &[
    "github.com",
    "ssh.github.com",
    "gitlab.com",
    "bitbucket.org",
    "gitee.com",
    "huggingface.co",
    "hf.co",
    "codeberg.org",
    "sourcehut.org",
    "git.sr.ht",
    "vs-ssh.visualstudio.com",
    "ssh.dev.azure.com",
    "localhost",
    "127.0.0.1",
    "::1",
];

#[derive(Default, Clone)]
struct RawBlock {
    alias: String,
    hostname: Option<String>,
    user: Option<String>,
    port: Option<u16>,
    identity_file: Option<String>,
    proxy_jump: Option<String>,
}

/// Locate `~/.ssh/config` (honors `LUMEN_SSH_CONFIG` and `SSH_DIR` for Docker mounts).
pub fn resolve_ssh_config_path() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("LUMEN_SSH_CONFIG") {
        let p = PathBuf::from(explicit.trim());
        return p.is_file().then_some(p);
    }
    if let Ok(ssh_dir) = std::env::var("SSH_DIR") {
        let p = PathBuf::from(ssh_dir.trim()).join("config");
        return p.is_file().then_some(p);
    }
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .ok()?;
    let p = PathBuf::from(home).join(".ssh").join("config");
    p.is_file().then_some(p)
}

pub fn discover_ssh_config(existing: &[HostRecord]) -> SshConfigDiscovery {
    let Some(path) = resolve_ssh_config_path() else {
        return SshConfigDiscovery {
            config_path: None,
            entries: Vec::new(),
        };
    };
    discover_at(&path, existing)
}

pub(crate) fn discover_at(path: &Path, existing: &[HostRecord]) -> SshConfigDiscovery {
    let mut visited = HashSet::new();
    let mut order = Vec::new();
    let mut blocks: HashMap<String, RawBlock> = HashMap::new();
    let base_dir = path.parent().unwrap_or_else(|| Path::new("."));
    parse_file(path, base_dir, &mut visited, &mut order, &mut blocks);

    let existing_keys: HashSet<String> = existing
        .iter()
        .flat_map(|h| {
            let mut v = vec![h.id.to_ascii_lowercase(), h.name.to_ascii_lowercase()];
            if let Some(a) = &h.address {
                v.push(a.to_ascii_lowercase());
                if h.mode == lumen_core::HostMode::Ssh {
                    if let Ok(target) = crate::ssh_poller::parse_ssh_target(a) {
                        let host = target.destination.rsplit('@').next().unwrap_or_default();
                        v.push(host.to_ascii_lowercase());
                    }
                }
            }
            v
        })
        .collect();

    let entries = order
        .into_iter()
        .filter_map(|alias| blocks.remove(&alias))
        .map(|b| {
            let lower_alias = b.alias.to_ascii_lowercase();
            let lower_host = b.hostname.as_deref().unwrap_or("").to_ascii_lowercase();
            let skip_reason = classify_skip(&lower_alias, &lower_host).or_else(|| {
                if crate::ssh_sync::enabled() {
                    crate::ssh_sync::skip_reason(&b.alias, b.user.as_deref())
                } else {
                    None
                }
            });
            let already_added = existing_keys.contains(&lower_alias)
                || (!lower_host.is_empty() && existing_keys.contains(&lower_host));

            SshConfigCandidate {
                alias: b.alias,
                hostname: b.hostname,
                user: b.user,
                port: b.port,
                identity_file: b.identity_file,
                proxy_jump: b.proxy_jump,
                already_added,
                skip_reason,
            }
        })
        .collect();

    SshConfigDiscovery {
        config_path: Some(path.display().to_string()),
        entries,
    }
}

fn classify_skip(alias_lower: &str, hostname_lower: &str) -> Option<String> {
    if alias_lower.starts_with('-') || crate::ssh_poller::parse_ssh_target(alias_lower).is_err() {
        return Some("Invalid SSH alias".into());
    }
    if [alias_lower, hostname_lower].iter().any(|s| {
        s.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified())
    }) {
        return Some("Local address".into());
    }
    for &dom in IGNORED_DOMAINS {
        if alias_lower == dom
            || hostname_lower == dom
            || hostname_lower.ends_with(&format!(".{dom}"))
            || alias_lower.contains("github")
            || alias_lower.contains("gitlab")
        {
            return Some("Git / local alias".into());
        }
    }
    None
}

fn parse_file(
    path: &Path,
    ssh_dir: &Path,
    visited: &mut HashSet<PathBuf>,
    order: &mut Vec<String>,
    blocks: &mut HashMap<String, RawBlock>,
) {
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if !visited.insert(canonical) {
        return;
    }
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    parse_str(&text, ssh_dir, visited, order, blocks);
}

fn parse_str(
    text: &str,
    ssh_dir: &Path,
    visited: &mut HashSet<PathBuf>,
    order: &mut Vec<String>,
    blocks: &mut HashMap<String, RawBlock>,
) {
    let mut active_aliases: Vec<String> = Vec::new();
    let mut in_match = false;

    for raw_line in text.lines() {
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        let Some((key, val)) = split_kv(line) else {
            continue;
        };
        let key_lower = key.to_ascii_lowercase();
        let val = unquote(val);

        match key_lower.as_str() {
            "include" => {
                for pat in val.split_whitespace() {
                    for inc_path in expand_include(pat, ssh_dir) {
                        parse_file(&inc_path, ssh_dir, visited, order, blocks);
                    }
                }
            }
            "match" => {
                in_match = true;
                active_aliases.clear();
            }
            "host" => {
                in_match = false;
                active_aliases.clear();
                for token in val.split_whitespace() {
                    let alias = unquote(token);
                    if alias.is_empty()
                        || alias.contains('*')
                        || alias.contains('?')
                        || alias.starts_with('!')
                    {
                        continue;
                    }
                    if !blocks.contains_key(alias) {
                        order.push(alias.to_string());
                        blocks.insert(
                            alias.to_string(),
                            RawBlock {
                                alias: alias.to_string(),
                                ..Default::default()
                            },
                        );
                    }
                    active_aliases.push(alias.to_string());
                }
            }
            _ if in_match || active_aliases.is_empty() => {}
            "hostname" => {
                for a in &active_aliases {
                    if let Some(b) = blocks.get_mut(a) {
                        b.hostname.get_or_insert_with(|| val.to_string());
                    }
                }
            }
            "user" => {
                for a in &active_aliases {
                    if let Some(b) = blocks.get_mut(a) {
                        b.user.get_or_insert_with(|| val.to_string());
                    }
                }
            }
            "port" => {
                if let Ok(p) = val.parse::<u16>() {
                    for a in &active_aliases {
                        if let Some(b) = blocks.get_mut(a) {
                            b.port.get_or_insert(p);
                        }
                    }
                }
            }
            "identityfile" => {
                for a in &active_aliases {
                    if let Some(b) = blocks.get_mut(a) {
                        b.identity_file.get_or_insert_with(|| val.to_string());
                    }
                }
            }
            "proxyjump" => {
                for a in &active_aliases {
                    if let Some(b) = blocks.get_mut(a) {
                        b.proxy_jump.get_or_insert_with(|| val.to_string());
                    }
                }
            }
            _ => {}
        }
    }
}

fn expand_include(pattern: &str, ssh_dir: &Path) -> Vec<PathBuf> {
    let expanded = if let Some(rest) = pattern.strip_prefix("~/") {
        let home = std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .unwrap_or_default();
        PathBuf::from(home).join(rest)
    } else {
        let p = PathBuf::from(pattern);
        if p.is_absolute() {
            p
        } else {
            ssh_dir.join(p)
        }
    };

    let pat_str = expanded.to_string_lossy();
    if !pat_str.contains('*') {
        return expanded.exists().then_some(expanded).into_iter().collect();
    }

    // Simple single-level wildcard expansion (e.g. `config.d/*` or `config.d/*.conf`)
    let Some(parent) = expanded.parent() else {
        return Vec::new();
    };
    let Some(file_pat) = expanded.file_name().and_then(|s| s.to_str()) else {
        return Vec::new();
    };
    let (prefix, suffix) = file_pat.split_once('*').unwrap_or((file_pat, ""));
    let Ok(rd) = std::fs::read_dir(parent) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with(prefix) && n.ends_with(suffix))
                    .unwrap_or(false)
        })
        .collect();
    out.sort();
    out
}

fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    for (idx, ch) in line.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn split_kv(line: &str) -> Option<(&str, &str)> {
    let idx = line.find(|c: char| c.is_whitespace() || c == '=')?;
    let key = line[..idx].trim();
    let rest = line[idx + 1..].trim_start_matches(|c: char| c.is_whitespace() || c == '=');
    if key.is_empty() || rest.is_empty() {
        None
    } else {
        Some((key, rest.trim()))
    }
}

fn unquote(s: &str) -> &str {
    s.strip_prefix('"')
        .and_then(|x| x.strip_suffix('"'))
        .unwrap_or(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hosts_skips_wildcards_and_git_domains() {
        let sample = r#"
# Homelab hosts
Host *
    ServerAliveInterval 30

Host github.com
    HostName ssh.github.com
    User git

Host router
    HostName 192.168.1.1
    User root
    Port 22

Host gpu-box
    HostName 10.0.0.50
    User ubuntu
    Port 2222
    ProxyJump bastion
    IdentityFile ~/.ssh/id_ed25519
"#;
        let mut visited = HashSet::new();
        let mut order = Vec::new();
        let mut blocks = HashMap::new();
        parse_str(sample, Path::new("."), &mut visited, &mut order, &mut blocks);

        assert_eq!(order, vec!["github.com", "router", "gpu-box"]);
        assert!(classify_skip("github.com", "ssh.github.com").is_some());
        assert!(classify_skip("router", "192.168.1.1").is_none());

        let gpu = &blocks["gpu-box"];
        assert_eq!(gpu.hostname.as_deref(), Some("10.0.0.50"));
        assert_eq!(gpu.user.as_deref(), Some("ubuntu"));
        assert_eq!(gpu.port, Some(2222));
        assert_eq!(gpu.proxy_jump.as_deref(), Some("bastion"));
    }
}
