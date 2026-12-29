//! The device the app connected to last (`host::last_device`): last-device.json in the data
//! folder, so a launch can connect to it again.

use std::path::Path;
use std::sync::Arc;

use openspindle_host::last_device::{ConnectTarget as Stored, LastDevice};
use openspindle_ports::{BoxFuture, ConnectTarget, HostError, LastDevicePort};

pub struct HostLastDevice {
    store: Arc<LastDevice>,
}

impl HostLastDevice {
    pub fn new(user_data: &Path) -> Self {
        Self { store: Arc::new(LastDevice::new(user_data)) }
    }
}

impl LastDevicePort for HostLastDevice {
    fn read(&self) -> BoxFuture<'_, Option<ConnectTarget>> {
        let store = self.store.clone();
        Box::pin(async move {
            let stored = tokio::task::spawn_blocking(move || store.read()).await.ok().flatten()?;
            Some(ConnectTarget { host: stored.host, port: stored.port, name: stored.name })
        })
    }

    fn remember(&self, device: ConnectTarget) -> BoxFuture<'_, Result<(), HostError>> {
        let store = self.store.clone();
        let stored = Stored { host: device.host, port: device.port, name: device.name };
        Box::pin(async move {
            tokio::task::spawn_blocking(move || store.remember(&stored))
                .await
                .map_err(|error| HostError::NotAvailable(error.to_string()))?
                .map_err(|error| HostError::Io {
                    path: "last-device.json".into(),
                    message: error.to_string(),
                })
        })
    }
}
