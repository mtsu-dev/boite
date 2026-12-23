//! placeholder
use crate::App;
pub struct Known;
pub fn stop(app: &'static App, id: &str) {
    if let Some(off) = app.plugins.lock().off.get(id) {
        off.notify_waiters();
    }
}
