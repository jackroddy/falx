//! Timings on stderr, switched on by `FALX_GUI_TIMING=1`.

use std::sync::OnceLock;

pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("FALX_GUI_TIMING").is_ok_and(|v| v == "1"))
}
