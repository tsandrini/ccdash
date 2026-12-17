//! What the configuration names of the store: how long the history is
//! kept. The store itself is the data layer's `store`.

/// How long the history is kept: nothing goes by age unless one is set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Keep {
    /// Days everything is kept (`store.retention_days`); 0 keeps it for good.
    pub days: u32,
    /// Days the long texts are kept (`store.text_days`): prompts, replies
    /// and tool output go after them, their numbers stay. 0 keeps the
    /// texts as long as the rest.
    pub text_days: u32,
}

impl Keep {
    const DAY_MS: i64 = 86_400_000;

    /// Before when everything goes, at `now`; none when nothing does.
    pub fn cutoff(self, now: i64) -> Option<i64> {
        (self.days > 0).then(|| now - i64::from(self.days) * Self::DAY_MS)
    }

    /// Before when the texts go, at `now`: the shorter of the two ages.
    pub fn text_cutoff(self, now: i64) -> Option<i64> {
        let days = match (self.days, self.text_days) {
            (0, 0) => return None,
            (0, days) | (days, 0) => days,
            (all, texts) => all.min(texts),
        };
        Some(now - i64::from(days) * Self::DAY_MS)
    }
}
