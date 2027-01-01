//! What `placewright-server admin` does, beside a game that may be running: each writes the
//! panel's file, which the panel reads at each request.

use std::path::Path;

use crate::address::Allowed;
use crate::store::{Limits, Store, FILE_NAME};
use crate::{password, wall_clock};

/// The address of what was done at the server's own machine.
const HERE: &str = "the server's machine";

/// The admin's user name, if there is a password.
pub fn name_now(folder: &Path) -> Result<Option<String>, String> {
    if !folder.join(FILE_NAME).is_file() {
        return Ok(None);
    }
    on_file(folder, async |store| {
        Ok(store.login().await?.map(|login| login.name))
    })
}

/// Sets the admin's user name and password, and ends every session. An error says what is
/// wrong with them.
pub fn set_password(folder: &Path, name: &str, password: &str) -> Result<(), String> {
    let name = password::name(name)?;
    password::check(password, &name)?;
    let hash = password::hash(password)?;
    on_file(folder, async |store| {
        store.set_login(&name, &hash).await?;
        let action = "Set the username and the password with admin set-password";
        store.add_action(HERE, action, wall_clock()).await
    })
}

/// Lets the panel be used from any address again. `false` if it could be already.
pub fn allow_any_address(folder: &Path) -> Result<bool, String> {
    if !folder.join(FILE_NAME).is_file() {
        return Ok(false);
    }
    on_file(folder, async |store| {
        let limits = store.limits().await?;
        let allowed = Allowed::default();
        if limits.allowed == allowed {
            return Ok(false);
        }
        store.set_limits(&Limits { allowed, ..limits }).await?;
        let action = "Allowed any address with admin allow-any-address";
        store.add_action(HERE, action, wall_clock()).await?;
        Ok(true)
    })
}

/// Opens the file, has `act` use it and closes it.
pub(crate) fn on_file<T>(
    folder: &Path,
    act: impl AsyncFnOnce(&Store) -> Result<T, sqlx::Error>,
) -> Result<T, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .map_err(|error| format!("cannot start a runtime: {error}"))?;
    runtime.block_on(async {
        let store = Store::open(folder).await?;
        let done = act(&store).await;
        store.close().await;
        done.map_err(|error| format!("`{}`: {error}", folder.join(FILE_NAME).display()))
    })
}
