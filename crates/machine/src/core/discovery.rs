//! Finding machines on the local network from the announcements they
//! broadcast.

use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::rc::Rc;

use openspindle_machine_contract::snapshot::{ConnectTarget, NetworkDevice};
use tokio::net::UdpSocket;
use tokio::sync::{Notify, oneshot};

use crate::firmware::adapter::FirmwareAdapter;

use super::errors::{MachineResult, connection_lost};
use super::ports::sleep_ms;

const LISTEN_MS: f64 = 3000.0;
const MAX_DEVICES: usize = 128;
/// The largest datagram a socket receives.
const DATAGRAM_BYTES: usize = 64 * 1024;

fn address(host: &str, port: u16) -> String {
    format!("{host}:{port}")
}

type Found = MachineResult<Vec<NetworkDevice>>;

/// One listening window: who waits for it, and what ends it early.
struct Window {
    waiters: Vec<oneshot::Sender<Found>>,
    stop: Rc<Notify>,
}

struct Inner {
    adapter: &'static dyn FirmwareAdapter,
    window: RefCell<Option<Window>>,
    /// The latest announcement per host and port, from every listening window so far: devices on
    /// one host, such as two simulators, keep their own names.
    heard: RefCell<HashMap<String, NetworkDevice>>,
}

/// Passive announcements only: no broadcast probe and no automatic connection.
pub struct DiscoveryService {
    inner: Rc<Inner>,
}

impl DiscoveryService {
    pub fn new(adapter: &'static dyn FirmwareAdapter) -> Self {
        Self {
            inner: Rc::new(Inner {
                adapter,
                window: RefCell::new(None),
                heard: RefCell::new(HashMap::new()),
            }),
        }
    }

    /// Concurrent callers share one listening window.
    pub fn discover(&self) -> impl Future<Output = Found> + use<> {
        let (settle, settled) = oneshot::channel();
        let started = {
            let mut window = self.inner.window.borrow_mut();
            match window.as_mut() {
                Some(window) => {
                    window.waiters.push(settle);
                    None
                }
                None => {
                    let stop = Rc::new(Notify::new());
                    *window = Some(Window { waiters: vec![settle], stop: stop.clone() });
                    Some(stop)
                }
            }
        };
        if let Some(stop) = started {
            let inner = self.inner.clone();
            tokio::task::spawn_local(async move {
                let found = listen(&inner, &stop).await;
                let window = inner.window.borrow_mut().take();
                for waiter in window.map(|window| window.waiters).unwrap_or_default() {
                    let _ = waiter.send(found.clone());
                }
            });
        }
        async move { settled.await.unwrap_or_else(|_| Err(connection_lost("LAN discovery failed: it stopped."))) }
    }

    /// The device that announced itself at a host and port, if one was heard.
    pub fn announced(&self, host: &str, port: u16) -> Option<NetworkDevice> {
        self.inner.heard.borrow().get(&address(host, port)).cloned()
    }

    /// The name a device at a host and port announces, listening once if it has not been heard
    /// yet. None when nothing announces there (or listening fails): the caller names it by host.
    pub async fn name_of(&self, target: &ConnectTarget) -> Option<String> {
        if let Some(known) = self.announced(&target.host, target.port) {
            return Some(known.name);
        }
        self.discover().await.ok()?;
        self.announced(&target.host, target.port).map(|device| device.name)
    }

    /// Stops listening; a window in progress ends now with what it heard.
    pub fn dispose(&self) {
        if let Some(window) = self.inner.window.borrow().as_ref() {
            window.stop.notify_one();
        }
    }
}

/// A socket on the discovery port that shares it, as other apps listening for announcements
/// (Makera's own) do.
fn bind(port: u16) -> std::io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    #[cfg(unix)]
    socket.set_reuse_port(true)?;
    socket.set_nonblocking(true)?;
    socket.bind(&std::net::SocketAddr::from(([0, 0, 0, 0], port)).into())?;
    UdpSocket::from_std(socket.into())
}

/// Listens for one window, or until stopped, and returns the devices heard in it by name.
async fn listen(inner: &Inner, stop: &Notify) -> Found {
    let port = inner.adapter.discovery_port();
    let failed = |error: std::io::Error| connection_lost(format!("LAN discovery failed: {error}"));
    let socket = bind(port).map_err(failed)?;
    let mut found: HashMap<String, NetworkDevice> = HashMap::new();
    let mut buffer = vec![0u8; DATAGRAM_BYTES];
    let window = sleep_ms(LISTEN_MS);
    tokio::pin!(window);
    loop {
        tokio::select! {
            () = &mut window => break,
            () = stop.notified() => break,
            received = socket.recv_from(&mut buffer) => {
                let (count, sender) = received.map_err(failed)?;
                let data = buffer.get(..count).unwrap_or_default();
                let Some(device) = inner.adapter.parse_discovery(data, &sender.ip().to_string()) else { continue };
                let key = address(&device.host, device.port);
                if found.len() < MAX_DEVICES {
                    found.insert(key.clone(), device.clone());
                }
                let mut heard = inner.heard.borrow_mut();
                if heard.len() < MAX_DEVICES || heard.contains_key(&key) {
                    heard.insert(key, device);
                }
            }
        }
    }
    let mut devices: Vec<NetworkDevice> = found.into_values().collect();
    devices.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(devices)
}
