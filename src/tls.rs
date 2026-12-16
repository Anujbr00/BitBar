use std::sync::Once;

static INSTALL: Once = Once::new();

/// Install the cached Ring crypto provider before Reqwest creates its runtime/client.
#[allow(deprecated)] // Ring is explicit here to avoid the broken AWS-LC linker in this environment.
pub fn ensure_ring_provider() {
    INSTALL.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}
