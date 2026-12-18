/// Ensure a TLS crypto provider is installed on Unix (rustls/ring); Windows uses native SChannel.
pub fn ensure_ring_provider() {
    #[cfg(unix)]
    {
        use std::sync::Once;
        static INSTALL: Once = Once::new();
        INSTALL.call_once(|| {
            #[allow(deprecated)]
            // Ring is explicit here to avoid the broken AWS-LC linker in this environment.
            let _ = rustls::crypto::ring::default_provider().install_default();
        });
    }
}
