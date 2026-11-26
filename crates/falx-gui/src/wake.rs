use std::sync::Arc;

/// A function that wakes the window so it draws a frame, callable from any thread.
pub type Wake = Arc<dyn Fn() + Send + Sync>;
