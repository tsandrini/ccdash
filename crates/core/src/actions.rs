//! What a launch may ask for: the bounds the hub checks a request against
//! before the collector's `actions` carries it out.

/// What a launch may ask for besides the configured default.
pub const PERMISSION_MODES: &[&str] = &["plan", "acceptEdits"];

/// The effort levels a launch may ask for (`claude --effort`).
pub const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

/// Longest prompt a launch takes, in characters.
pub const MAX_PROMPT: usize = 20_000;

/// Aliases (`opus`, `haiku`) and full names (`claude-opus-5-5[1m]`).
pub fn valid_model(model: &str) -> bool {
    !model.is_empty()
        && model.len() <= 64
        && !model.starts_with('-')
        && model
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '[' | ']'))
}
