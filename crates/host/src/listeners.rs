use std::sync::{Arc, Mutex};

type Listener<T> = Arc<dyn Fn(&T) + Send + Sync>;
/// The last id given out, and the listeners by id.
type Entries<T> = (u64, Vec<(u64, Listener<T>)>);

/// Listeners to something that happens, such as a menu command; each is called outside the
/// lock, so a listener may add or remove listeners.
pub struct Listeners<T> {
    inner: Mutex<Entries<T>>,
}

impl<T> Default for Listeners<T> {
    fn default() -> Self {
        Self { inner: Mutex::new((0, Vec::new())) }
    }
}

impl<T> Listeners<T> {
    fn lock(&self) -> std::sync::MutexGuard<'_, Entries<T>> {
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The id `remove` takes.
    pub fn add(&self, listener: impl Fn(&T) + Send + Sync + 'static) -> u64 {
        let mut inner = self.lock();
        inner.0 += 1;
        let id = inner.0;
        inner.1.push((id, Arc::new(listener)));
        id
    }

    pub fn remove(&self, id: u64) {
        self.lock().1.retain(|(listener, _)| *listener != id);
    }

    pub fn is_empty(&self) -> bool {
        self.lock().1.is_empty()
    }

    pub fn emit(&self, value: &T) {
        let listeners: Vec<Listener<T>> =
            self.lock().1.iter().map(|(_, listener)| listener.clone()).collect();
        for listener in listeners {
            listener(value);
        }
    }
}
