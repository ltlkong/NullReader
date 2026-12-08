//! [`TemplateStore`] on Valkey (the key: [`keys::templates`]).

use std::collections::HashMap;
use std::sync::LazyLock;

use async_trait::async_trait;
use redis::Script;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::conn::Kv;
use super::keys;
use super::lua;
use super::signals::{self, fields};
use crate::stores::{BusError, Hear};
use crate::templates::{
    OriginTemplates, StoredTemplate, TemplateChange, TemplateStore, VERSION_FIELD,
};

static WRITE_SCRIPT: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[include_str!("scripts/template_write.lua")]));

/// The origins' templates in Valkey.
#[derive(Debug, Clone)]
pub struct ValkeyTemplateStore {
    kv: Kv,
}

impl ValkeyTemplateStore {
    /// The origins' templates on the connection `kv`.
    pub fn new(kv: Kv) -> Self {
        Self { kv }
    }
}

/// An origin's templates as read: its hash's fields.
fn templates_of(key: &str, fields: HashMap<String, String>) -> Result<OriginTemplates, BusError> {
    let mut read = OriginTemplates::default();
    // A field that does not read fails the read, with the key.
    let unread = |what: String, source: Option<serde_json::Error>| BusError::Decode {
        key: key.to_owned(),
        what,
        source: source.map(Into::into),
    };
    for (field, value) in fields {
        if field == VERSION_FIELD {
            read.version = value
                .parse()
                .map_err(|_| unread(format!("{VERSION_FIELD}: {value:?} is no version"), None))?;
        } else {
            let template = serde_json::from_str::<StoredTemplate>(&value)
                .map_err(|err| unread(format!("{field}: not a template"), Some(err)))?;
            read.templates.push(template);
        }
    }
    read.templates.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(read)
}

#[async_trait]
impl TemplateStore for ValkeyTemplateStore {
    async fn read(&self, origin: &str) -> Result<OriginTemplates, BusError> {
        let key = keys::templates(origin);
        let fields: HashMap<String, String> = redis::cmd("HGETALL")
            .arg(&key)
            .query_async(&mut self.kv.conn())
            .await?;
        templates_of(&key, fields)
    }

    async fn write(
        &self,
        origin: &str,
        version: u64,
        template: &StoredTemplate,
    ) -> Result<bool, BusError> {
        let cfg = json!({
            "version": version.to_string(),
            "origin": origin,
            "id": template.id,
            "template": serde_json::to_string(template)?,
            "until": template.forgotten_at_ms.to_string(),
        });
        let wrote: i64 = lua::call(&WRITE_SCRIPT, &[keys::templates(origin)], &cfg)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(wrote == 1)
    }

    fn follow(&self, shutdown: CancellationToken, hear: Hear<TemplateChange>) {
        let read = |message: &str| change(message).map(|change| vec![change]);
        signals::hear(&self.kv, keys::CH_HELD_TEMPLATES, shutdown, read, hear);
    }
}

/// A filing as published on [`keys::CH_HELD_TEMPLATES`].
fn change(message: &str) -> Result<TemplateChange, String> {
    let ["filed", origin, version, json] = fields(message)[..] else {
        return Err("no such change".into());
    };
    Ok(TemplateChange {
        origin: origin.to_string(),
        version: version
            .parse()
            .map_err(|_| format!("{version:?} is no version"))?,
        template: serde_json::from_str(json).map_err(|err| err.to_string())?,
    })
}

#[cfg(test)]
#[path = "../../tests/unit/valkey/templates.rs"]
mod tests;
