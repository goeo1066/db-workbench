use crate::{CoreError, CoreResult, Profile, SecretPolicy};
use std::{collections::BTreeMap, fmt};
use zeroize::Zeroizing;

pub struct Credentials(Zeroizing<String>);
impl Credentials {
    pub fn new(password: impl Into<String>) -> Self {
        Self(Zeroizing::new(password.into()))
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}
impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Credentials([REDACTED])")
    }
}
pub trait SecretStore: Send + Sync {
    fn get(&self, key: &str) -> CoreResult<Option<Credentials>>;
    fn set(&self, key: &str, value: &Credentials) -> CoreResult<()>;
    fn delete(&self, key: &str) -> CoreResult<()>;
}
#[derive(Default)]
pub struct NativeSecrets;
#[cfg(any(target_os = "macos", target_os = "windows"))]
impl NativeSecrets {
    fn entry(key: &str) -> CoreResult<keyring::Entry> {
        keyring::Entry::new("io.github.goeo1066.db-workbench", key)
            .map_err(|_| CoreError::SecretStore)
    }
}
impl SecretStore for NativeSecrets {
    fn get(&self, key: &str) -> CoreResult<Option<Credentials>> {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            match Self::entry(key)?.get_password() {
                Ok(value) => Ok(Some(Credentials::new(value))),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(_) => Err(CoreError::SecretStore),
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let _ = key;
            Err(CoreError::SecretStore)
        }
    }
    fn set(&self, key: &str, value: &Credentials) -> CoreResult<()> {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            Self::entry(key)?
                .set_password(value.expose())
                .map_err(|_| CoreError::SecretStore)
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let _ = (key, value);
            Err(CoreError::SecretStore)
        }
    }
    fn delete(&self, key: &str) -> CoreResult<()> {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            match Self::entry(key)?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(_) => Err(CoreError::SecretStore),
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let _ = key;
            Err(CoreError::SecretStore)
        }
    }
}
/// Until-exit values are kept only here; Never values are not retained.
#[derive(Default)]
pub struct CredentialCache {
    values: BTreeMap<String, Credentials>,
}
impl CredentialCache {
    pub fn remember(
        &mut self,
        profile: &Profile,
        password: Credentials,
        native: &dyn SecretStore,
    ) -> CoreResult<()> {
        match profile.secret_policy {
            SecretPolicy::Never => {
                self.values.remove(&profile.credential_key());
                Ok(())
            }
            SecretPolicy::UntilExit => {
                self.values.insert(profile.credential_key(), password);
                Ok(())
            }
            SecretPolicy::OsStore => native.set(&profile.credential_key(), &password),
        }
    }
    pub fn retrieve(
        &self,
        profile: &Profile,
        native: &dyn SecretStore,
    ) -> CoreResult<Option<Credentials>> {
        match profile.secret_policy {
            SecretPolicy::Never => Ok(None),
            SecretPolicy::UntilExit => Ok(self
                .values
                .get(&profile.credential_key())
                .map(|value| Credentials::new(value.expose()))),
            SecretPolicy::OsStore => native.get(&profile.credential_key()),
        }
    }
    pub fn retain_profile(&mut self, profile: &Profile) {
        let prefix = format!("{}:", profile.id);
        let current = profile.credential_key();
        self.values.retain(|key, _| {
            !key.starts_with(&prefix)
                || (profile.secret_policy == SecretPolicy::UntilExit && key == &current)
        });
    }
    pub fn forget_profile(&mut self, id: &str) {
        let prefix = format!("{id}:");
        self.values.retain(|key, _| !key.starts_with(&prefix));
    }
    pub fn forget(&mut self, key: &str) {
        self.values.remove(key);
    }
}
