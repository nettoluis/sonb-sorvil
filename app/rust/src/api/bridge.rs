//! Minimal bridge surface for wave 1. The e-book reader API (open_book, load_section, ...)
//! is added in wave 2 as `api/reader.rs`, wrapping `reader_core`.

/// Version string of the native bridge, used as a smoke check that the library loaded.
#[flutter_rust_bridge::frb(sync)]
pub fn bridge_version() -> String {
    format!("sorvil-bridge {}", env!("CARGO_PKG_VERSION"))
}

#[flutter_rust_bridge::frb(init)]
pub fn init_app() {
    flutter_rust_bridge::setup_default_user_utils();
}

#[cfg(test)]
mod tests {
    #[test]
    fn version_mentions_bridge() {
        assert!(super::bridge_version().starts_with("sorvil-bridge "));
    }
}
