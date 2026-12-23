//! placeholder
use super::{choices::Choices, programs::{Ended, Program}};
use crate::{App, error::{Result, refuse}};
use api::plugins::{GatewayState, GatewayStatus};
use tokio::sync::watch;
pub fn state(app: &'static App, id: &str, one: &Program, chosen: &Choices) -> GatewayState {
    GatewayState { enabled: chosen.gateway.enabled, autostart: chosen.gateway.autostart, status: GatewayStatus::Stopped, port: chosen.port.unwrap_or(8787), version: one.version.clone(), pid: one.pid, exit_code: one.exit_code, error: one.error.clone(), started_at: one.started_at, data_dir: app.dir.join(id).to_string_lossy().into() }
}
pub async fn run(_app: &'static App, id: &str, _stopped: &mut watch::Receiver<bool>) -> Result<Option<Ended>> { refuse!("{id}: later") }
pub async fn settled(_app: &'static App, _id: &str) {}
pub async fn drain(_app: &'static App, _id: &str, _version: &str) -> bool { false }
pub async fn replace(_app: &'static App, _manifest: &api::plugins::Manifest, _last: Option<&super::disk::Installed>, swap: super::disk::Swap) -> Result<()> { swap.settle(); Ok(()) }
