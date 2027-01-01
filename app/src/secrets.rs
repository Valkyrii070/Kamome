//! The backup password, in the desktop's keyring (GNOME Keyring, through
//! the Secret Service). Kamome never writes a password to a file of its
//! own.

use kamome_engine::Target;
use std::collections::HashMap;

fn attributes(target: &Target) -> HashMap<&'static str, String> {
    HashMap::from([("application", "kamome".to_string()), ("server", target.url.clone()), ("user", target.user.clone())])
}

fn runtime() -> Result<&'static tokio::runtime::Runtime, String> {
    static RT: std::sync::OnceLock<Result<tokio::runtime::Runtime, String>> = std::sync::OnceLock::new();
    RT.get_or_init(|| tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().map_err(|e| e.to_string()))
        .as_ref()
        .map_err(|e| e.clone())
}

/// The saved password for a backup server, if there is one. Call from a
/// background thread: it waits for the keyring.
pub fn lookup(target: &Target) -> Result<Option<String>, String> {
    runtime()?.block_on(async {
        let keyring = oo7::Keyring::new().await.map_err(|e| e.to_string())?;
        let _ = keyring.unlock().await;
        let items = keyring.search_items(&attributes(target)).await.map_err(|e| e.to_string())?;
        let Some(item) = items.first() else { return Ok(None) };
        let secret = item.secret().await.map_err(|e| e.to_string())?;
        Ok(String::from_utf8(secret.to_vec()).ok())
    })
}

pub fn save(target: &Target, password: &str) -> Result<(), String> {
    runtime()?.block_on(async {
        let keyring = oo7::Keyring::new().await.map_err(|e| e.to_string())?;
        let _ = keyring.unlock().await;
        keyring
            .create_item(&format!("Kamome backup: {} at {}", target.user, target.url), &attributes(target), password, true)
            .await
            .map_err(|e| e.to_string())
    })
}

pub fn forget(target: &Target) -> Result<(), String> {
    runtime()?.block_on(async {
        let keyring = oo7::Keyring::new().await.map_err(|e| e.to_string())?;
        let _ = keyring.unlock().await;
        keyring.delete(&attributes(target)).await.map_err(|e| e.to_string())
    })
}
