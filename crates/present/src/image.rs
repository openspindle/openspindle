//! Pictures view models show: an image by key, its encoded bytes once the app has fetched them
//! through the assets port, and the icon drawn in its place until then or when there are none.

use std::borrow::Cow;
use std::sync::Arc;

use openspindle_app::AppState;

use crate::icon::IconId;

/// An image's identity: its asset key, a path relative to `assets/` (`images/<name>.png`). The UI
/// caches the decoded image under it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ImageKey(pub Cow<'static, str>);

impl ImageKey {
    /// The image at `path` (relative to `assets/`).
    pub const fn bundled(path: &'static str) -> Self {
        Self(Cow::Borrowed(path))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// An image, fitted into the space it is given (`object-contain`): its key, its encoded PNG once
/// fetched (`None` until then, or when there is none), and the icon shown instead meanwhile.
#[derive(Clone, PartialEq, Eq)]
pub struct ImageVm {
    pub key: ImageKey,
    pub bytes: Option<Arc<[u8]>>,
    pub fallback: IconId,
}

impl std::fmt::Debug for ImageVm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImageVm")
            .field("key", &self.key)
            .field("bytes", &self.bytes.as_ref().map(|b| b.len()))
            .field("fallback", &self.fallback)
            .finish()
    }
}

/// The picture at asset `key` as the app has it: its bytes once fetched (`AppState::images`),
/// else `fallback`. The keys come from the outline (a machine definition's image, a fixture's, a strategy's).
pub fn image_vm(state: &AppState, key: &str, fallback: IconId) -> ImageVm {
    ImageVm { key: ImageKey(Cow::Owned(key.to_owned())), bytes: state.image(key).cloned(), fallback }
}
