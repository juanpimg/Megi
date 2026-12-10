//! localStorage/sessionStorage provider synchronization for the VM host
//! (split from `dom_host_state` for the per-file size cap).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use super::dom_host_state::NativeHostState;

pub(super) fn sync_storage_before(
    is_local: bool,
    target: &mut HashMap<String, String>,
    state: &Arc<Mutex<NativeHostState>>,
) {
    #[cfg(any(feature = "js", feature = "native-vm"))]
    {
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        let already = if is_local {
            st.local_loaded
        } else {
            st.session_loaded
        };
        if already {
            return;
        }
        if is_local {
            st.local_loaded = true;
        } else {
            st.session_loaded = true;
        }
        let loader = st.storage_load.clone();
        drop(st);
        if let Some(load_fn) = loader {
            let kind = if is_local {
                crate::host::StorageKind::Local
            } else {
                crate::host::StorageKind::Session
            };
            for (k, v) in load_fn(kind) {
                target.entry(k).or_insert(v);
            }
        }
    }
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    let _ = (is_local, target, state);
}

pub(super) fn sync_storage_after(
    id: u16,
    map: &HashMap<String, String>,
    state: &Arc<Mutex<NativeHostState>>,
) {
    #[cfg(any(feature = "js", feature = "native-vm"))]
    {
        if !matches!(id, 353..=355 | 358..=360) {
            return;
        }
        let is_local = (352..=356).contains(&id);
        let saver = state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .storage_save
            .clone();
        if let Some(save_fn) = saver {
            let kind = if is_local {
                crate::host::StorageKind::Local
            } else {
                crate::host::StorageKind::Session
            };
            let pairs: Vec<(String, String)> =
                map.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            save_fn(kind, &pairs);
        }
    }
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    let _ = (id, map, state);
}
