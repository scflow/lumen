//! Rules and delivery destinations can independently follow the system or use
//! a saved host copy. An empty custom profile must stay empty across restarts.
use crate::storage::Storage;
use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::Serialize;
use std::collections::HashMap;

pub(crate) fn owner<'a>(db: &Connection, host: &'a str, section: &str) -> Result<&'a str> {
    let custom: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM monitor_profiles WHERE host_id=? AND section=? AND custom=1)",
        params![host, section],
        |r| r.get(0),
    )?;
    Ok(if custom { host } else { "*" })
}

#[derive(Serialize)]
pub(crate) struct Profile {
    pub host_id: String,
    pub section: String,
    pub custom: bool,
}

pub(crate) fn list(storage: &Storage) -> Result<Vec<Profile>> {
    let db = storage.meta.lock().unwrap();
    let mut stmt = db.prepare("SELECT host_id,section,custom FROM monitor_profiles")?;
    let rows = stmt.query_map([], |r| {
        Ok(Profile {
            host_id: r.get(0)?,
            section: r.get(1)?,
            custom: r.get(2)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn initialize(db: &mut Connection) -> Result<()> {
    let tx = db.transaction()?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS monitor_profiles (
        host_id TEXT NOT NULL, section TEXT NOT NULL, custom INTEGER NOT NULL,
        PRIMARY KEY(host_id,section));
        CREATE TABLE IF NOT EXISTS notification_mutes (
        host_id TEXT NOT NULL, rule_key TEXT NOT NULL,
        PRIMARY KEY(host_id,rule_key));",
    )?;
    // Older versions allowed assigning individual global presets to one host.
    // Keep these enabled only on that host, leaving a disabled system preset.
    let targeted: Vec<(String, String)> = tx
        .prepare(
            "SELECT id,host_id FROM alert_rules
        WHERE host_id!='*' AND id LIKE 'builtin-%' AND instr(id,'@')=0",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, host) in targeted {
        let new_id = copy_rule(&tx, &id, &host)?;
        tx.execute(
            "UPDATE alert_rules SET host_id='*',enabled=0,webhook_url=NULL WHERE id=?",
            [&id],
        )?;
        tx.execute(
            "UPDATE alert_events SET rule_id=? WHERE host_id=? AND rule_id=? AND active=1",
            params![new_id, host, id],
        )?;
    }
    // Migrate the previous additive scopes once, preserving existing destinations
    // and any active incidents that came from a global rule.
    let legacy: Vec<(String, String)> = tx
        .prepare(
            "SELECT host_id,section FROM (
            SELECT host_id, 'rules' AS section FROM alert_rules
            UNION SELECT json_extract(settings,'$.host_id'), 'notifications'
                  FROM notification_channels WHERE json_valid(settings))
        WHERE host_id!='*' EXCEPT SELECT host_id,section FROM monitor_profiles",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (host, section) in legacy {
        switch(&tx, &host, &section, true)?;
    }
    // Add the new preset to existing copies, without filling an empty custom
    // profile or overriding a user who already disabled the driver warning.
    let missing_driver: Vec<String> = tx.prepare(
        "SELECT DISTINCT host_id FROM alert_rules
         WHERE host_id!='*' AND id LIKE 'builtin-%@%'
         EXCEPT SELECT host_id FROM alert_rules WHERE metric='gpu_driver'",
    )?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    for host in missing_driver {
        copy_rule(&tx, "builtin-gpu_driver", &host)?;
    }
    tx.commit()?;
    Ok(())
}

pub(crate) fn base_id(id: &str) -> &str {
    id.split_once('@').map_or(id, |(base, _)| base)
}

fn copy_rule(tx: &Transaction, id: &str, host: &str) -> Result<String> {
    let copy = format!("{id}@{}", uuid::Uuid::new_v4());
    tx.execute("INSERT INTO alert_rules(id,name,host_id,metric,threshold,duration_s,webhook_url,enabled,severity)
        SELECT ?,name,?,metric,threshold,duration_s,webhook_url,enabled,severity FROM alert_rules WHERE id=?",
        params![copy,host,id])?;
    Ok(copy)
}

fn copy_channels(tx: &Transaction, host: &str) -> Result<()> {
    tx.execute("INSERT INTO notification_mutes SELECT ?,rule_key FROM notification_mutes WHERE host_id='*'",[host])?;
    let ids:Vec<String>=tx.prepare("SELECT id FROM notification_channels WHERE json_extract(settings,'$.host_id')='*' ORDER BY rowid")?
        .query_map([],|r|r.get(0))?.collect::<rusqlite::Result<_>>()?;
    for id in ids {
        let copy = uuid::Uuid::new_v4().to_string();
        // Copy the sealed credentials without exposing them to the web client.
        tx.execute("INSERT INTO notification_channels(id,settings,credentials)
            SELECT ?1,json_set(settings,'$.id',?1,'$.host_id',?2),credentials FROM notification_channels WHERE id=?3",
            params![copy,host,id])?;
        tx.execute(
            "UPDATE notification_queue SET channel_id=? WHERE channel_id=? AND event_id IN
            (SELECT id FROM alert_events WHERE host_id=?)",
            params![copy, id, host],
        )?;
    }
    Ok(())
}

/// Map identical policies across a scope change, including their active incident.
/// Do not manufacture a recovery or send a second alert just for switching modes.
pub(crate) fn switch(
    tx: &Transaction,
    host: &str,
    section: &str,
    custom: bool,
) -> Result<HashMap<String, String>> {
    ensure!(
        !host.is_empty() && host != "*" && matches!(section, "rules" | "notifications"),
        "invalid profile"
    );
    let old: Option<bool> = tx
        .query_row(
            "SELECT custom FROM monitor_profiles WHERE host_id=? AND section=?",
            params![host, section],
            |r| r.get(0),
        )
        .optional()?;
    if old.unwrap_or(false) == custom {
        return Ok(HashMap::new());
    }
    tx.execute(
        "INSERT OR REPLACE INTO monitor_profiles(host_id,section,custom) VALUES(?,?,?)",
        params![host, section, custom],
    )?;
    if section == "notifications" {
        if old.is_none() {
            copy_channels(tx, host)?;
        } else {
            // A retry must not cross a change of destination.
            tx.execute(
                "DELETE FROM notification_queue WHERE event_id IN
                (SELECT id FROM alert_events WHERE host_id=?)",
                [host],
            )?;
        }
        return Ok(HashMap::new());
    }
    if old.is_none() {
        let ids: Vec<String> = tx
            .prepare("SELECT id FROM alert_rules WHERE host_id='*' ORDER BY rowid")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for id in ids {
            let exists:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM alert_rules WHERE host_id=? AND substr(id,1,instr(id,'@')-1)=?)",
                params![host,id],|r|r.get(0))?;
            if !exists {
                copy_rule(tx, &id, host)?;
            }
        }
    }
    let from = if custom { "*" } else { host };
    let mut mapping = HashMap::new();
    let mut stmt = tx.prepare(
        "SELECT s.id,h.id FROM alert_rules s JOIN alert_rules h
        ON s.id=substr(h.id,1,instr(h.id,'@')-1) AND s.metric=h.metric AND s.threshold=h.threshold
        AND s.duration_s=h.duration_s AND s.severity=h.severity
        WHERE s.host_id='*' AND h.host_id=? AND s.enabled=1 AND h.enabled=1",
    )?;
    for row in stmt.query_map([host], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })? {
        let (system, private) = row?;
        let (a, b) = if custom {
            (system, private)
        } else {
            (private, system)
        };
        tx.execute(
            "UPDATE alert_events SET rule_id=? WHERE rule_id=? AND host_id=? AND active=1",
            params![b, a, host],
        )?;
        mapping.insert(a, b);
    }
    tx.execute(
        "DELETE FROM notification_queue WHERE event_id IN (SELECT e.id FROM alert_events e
        JOIN alert_rules r ON r.id=e.rule_id WHERE e.host_id=? AND e.active=1 AND r.host_id=?)",
        params![host, from],
    )?;
    tx.execute(
        "UPDATE alert_events SET active=0 WHERE active=1 AND host_id=? AND rule_id IN
        (SELECT id FROM alert_rules WHERE host_id=?)",
        params![host, from],
    )?;
    Ok(mapping)
}

pub(crate) fn remove_host(tx: &Transaction, host: &str) -> Result<()> {
    ensure!(host != "*" && !host.is_empty(), "invalid host");
    tx.execute("DELETE FROM monitor_profiles WHERE host_id=?", [host])?;
    tx.execute("DELETE FROM notification_mutes WHERE host_id=?", [host])?;
    tx.execute("DELETE FROM alert_rules WHERE host_id=?", [host])?;
    tx.execute(
        "DELETE FROM notification_channels WHERE json_extract(settings,'$.host_id')=?",
        [host],
    )?;
    tx.execute("DELETE FROM notification_queue WHERE event_id IN (SELECT id FROM alert_events WHERE host_id=?)",[host])?;
    Ok(())
}
