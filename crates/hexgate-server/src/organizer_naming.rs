//! Bridge between `hexgate-organizer`'s generic `OrganizerNamingResolver` trait and
//! Hexgate's external UDS plugin host (`pluginhost`).
//!
//! For each naming call the bridge:
//! 1. Ensures the target plugin binary process is running (`ensure_client`).
//! 2. Pushes the bound plugin instance's current config (`upsert_instance`) so the plugin
//!    always computes names from fresh instance settings (templates, options, etc.).
//! 3. Calls `POST /v1/instances/{instance_id}/organizer/naming` with an
//!    `OrganizerNamingRequest` payload and parses `OrganizerNamingResponse`.

use std::sync::Arc;

use hexgate_core::{HexError, HexgateConfig, Result};
use serde_json::Value;

use hexgate_organizer::naming_hook::{
    normalize_naming_plugin_id, OrganizerNamingBinding, OrganizerNamingRequest,
    OrganizerNamingResolver, OrganizerNamingResponse,
};
use parking_lot::RwLock;

use crate::pluginhost::PluginHostManager;
use crate::state::{build_remote_plugin_instance_json, AppState};

struct PluginOrganizerNamingResolver {
    config: Arc<RwLock<HexgateConfig>>,
    plugin_host: Arc<PluginHostManager>,
}

impl OrganizerNamingResolver for PluginOrganizerNamingResolver {
    fn resolve_naming<'a>(
        &'a self,
        binding: &'a OrganizerNamingBinding,
        req: &'a OrganizerNamingRequest,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<OrganizerNamingResponse>> + Send + 'a,
        >,
    > {
        Box::pin(async move {
            let plugin_id = normalize_naming_plugin_id(&binding.plugin_id)
                .ok_or_else(|| HexError::InvalidInput("invalid naming plugin id".into()))?;
            let (client, _) = self.plugin_host.ensure_client(&plugin_id).await?;

            // Sync the bound instance's latest persisted config into the plugin process before
            // invoking naming (mirrors instance_action_typed in routes/plugins.rs).
            let instance = self
                .config
                .read()
                .plugins
                .instances
                .iter()
                .find(|inst| inst.id == binding.instance_id)
                .cloned()
                .ok_or_else(|| {
                    HexError::NotFound(format!(
                        "naming plugin instance '{}' not found (plugin '{}')",
                        binding.instance_id, plugin_id
                    ))
                })?;
            let global_proxy = self.config.read().system.proxy.clone();
            let category_hint = self.plugin_host.resolve_external_category(&plugin_id);
            let cfg_json = build_remote_plugin_instance_json(
                &instance,
                &instance.id,
                &plugin_id,
                &global_proxy,
                category_hint.as_deref(),
            );
            client.upsert_instance(&instance.id, &cfg_json).await?;

            let payload: Value = serde_json::to_value(req).map_err(|e| {
                HexError::Serialization(format!("encode organizer.naming request: {e}"))
            })?;
            let raw_resp = client
                .organizer_naming(&instance.id, &payload)
                .await?;
            // Plugin RPC responses may be raw or wrapped in an envelope (`data` / `result`).
            let unwrapped = raw_resp
                .get("data")
                .filter(|v| v.is_object())
                .or_else(|| raw_resp.get("result").filter(|v| v.is_object()))
                .cloned()
                .unwrap_or(raw_resp);
            serde_json::from_value::<OrganizerNamingResponse>(unwrapped).map_err(|e| {
                HexError::Serialization(format!(
                    "decode organizer.naming response from '{}/{}': {e}",
                    plugin_id, instance.id
                ))
            })
        })
    }
}

/// Creates a shared resolver from explicit config + plugin_host handles (no `AppState` cycle).
pub fn resolver_for_parts(
    config: Arc<RwLock<HexgateConfig>>,
    plugin_host: Arc<PluginHostManager>,
) -> Arc<dyn OrganizerNamingResolver> {
    Arc::new(PluginOrganizerNamingResolver {
        config,
        plugin_host,
    })
}

/// Creates a shared resolver handle bound to `state` for injection into organizer engines
/// and local organizers.
pub fn resolver_for_state(state: &AppState) -> Arc<dyn OrganizerNamingResolver> {
    resolver_for_parts(state.config.clone(), state.plugin_host.clone())
}
