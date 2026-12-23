//! Where the credentials live: the system's own vault, never the database.
use crate::Result;
use std::{collections::HashMap, sync::Mutex};

/// Small secrets by name. `set` replaces.
pub trait Vault: Send + Sync {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>>;
    fn set(&self, name: &str, secret: &[u8]) -> Result<()>;
    fn remove(&self, name: &str) -> Result<()>;
}

/// Forgets everything with the program. For tests.
#[derive(Default)]
pub struct MemoryVault(Mutex<HashMap<String, Vec<u8>>>);

impl MemoryVault {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Vec<u8>>> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Vault for MemoryVault {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.lock().get(name).cloned())
    }
    fn set(&self, name: &str, secret: &[u8]) -> Result<()> {
        self.lock().insert(name.into(), secret.into());
        Ok(())
    }
    fn remove(&self, name: &str) -> Result<()> {
        self.lock().remove(name);
        Ok(())
    }
}

/// The Windows Credential Manager, for this user on this computer.
#[cfg(windows)]
pub struct SystemVault {
    prefix: String,
}

#[cfg(windows)]
mod windows_vault {
    use super::*;
    use crate::Error;
    use windows_sys::Win32::{
        Foundation::{ERROR_NOT_FOUND, FILETIME, GetLastError},
        Security::Credentials::{
            CRED_MAX_CREDENTIAL_BLOB_SIZE, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW,
            CredFree, CredReadW, CredWriteW,
        },
    };

    impl SystemVault {
        /// `application` keeps this program's secrets apart from others'.
        pub fn new(application: &str) -> Self {
            Self { prefix: application.into() }
        }

        fn target(&self, name: &str) -> Vec<u16> {
            format!("{}/{name}", self.prefix).encode_utf16().chain([0]).collect()
        }
    }

    /// Call right after the function that failed.
    fn last_error() -> u32 {
        // SAFETY: no requirement.
        unsafe { GetLastError() }
    }

    impl Vault for SystemVault {
        fn get(&self, name: &str) -> Result<Option<Vec<u8>>> {
            let target = self.target(name);
            let mut found: *mut CREDENTIALW = std::ptr::null_mut();
            // SAFETY: a NUL-terminated name and an out-pointer to a local.
            if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) } == 0 {
                return match last_error() {
                    ERROR_NOT_FOUND => Ok(None),
                    code => Err(Error::Vault(format!("lecture impossible (erreur {code})"))),
                };
            }
            // SAFETY: on success `found` is a credential whose blob has the size
            // it says; it is copied before the one call that frees it.
            unsafe {
                let credential = &*found;
                let secret = if credential.CredentialBlobSize == 0 {
                    Vec::new()
                } else {
                    std::slice::from_raw_parts(credential.CredentialBlob, credential.CredentialBlobSize as usize)
                        .to_vec()
                };
                CredFree(found.cast());
                Ok(Some(secret))
            }
        }

        fn set(&self, name: &str, secret: &[u8]) -> Result<()> {
            if secret.len() > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize {
                return Err(Error::Vault("address too long for the Windows Credential Manager".into()));
            }
            let mut target = self.target(name);
            let mut secret = secret.to_vec();
            let mut user: Vec<u16> = "iptv\0".encode_utf16().collect();
            let credential = CREDENTIALW {
                Flags: 0,
                Type: CRED_TYPE_GENERIC,
                TargetName: target.as_mut_ptr(),
                Comment: std::ptr::null_mut(),
                LastWritten: FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 },
                CredentialBlobSize: secret.len() as u32,
                CredentialBlob: secret.as_mut_ptr(),
                Persist: CRED_PERSIST_LOCAL_MACHINE,
                AttributeCount: 0,
                Attributes: std::ptr::null_mut(),
                TargetAlias: std::ptr::null_mut(),
                UserName: user.as_mut_ptr(),
            };
            // SAFETY: every pointer is to a local that outlives the call, the
            // strings end in NUL and the blob has the size given.
            if unsafe { CredWriteW(&credential, 0) } == 0 {
                return Err(Error::Vault(format!("unable to write (error {})", last_error())));
            }
            Ok(())
        }

        fn remove(&self, name: &str) -> Result<()> {
            let target = self.target(name);
            // SAFETY: a NUL-terminated name.
            if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
                let code = last_error();
                if code != ERROR_NOT_FOUND {
                    return Err(Error::Vault(format!("suppression impossible (erreur {code})")));
                }
            }
            Ok(())
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn secrets_survive_in_the_windows_vault() {
            let vault = SystemVault::new(&format!("iptv-native-test-{}", std::process::id()));
            assert_eq!(vault.get("a").unwrap(), None);
            vault.set("a", b"un").unwrap();
            vault.set("a", "deux é".as_bytes()).unwrap();
            assert_eq!(vault.get("a").unwrap().unwrap(), "deux é".as_bytes());
            assert!(vault.set("a", &[0; 4000]).is_err());
            vault.remove("a").unwrap();
            vault.remove("a").unwrap();
            assert_eq!(vault.get("a").unwrap(), None);
        }
    }
}
