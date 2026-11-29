//! Background scoring of merge requests (filled in by the scoring worker).

/// Queue of merge requests whose preview score must be (re)computed.
#[derive(Default)]
pub struct ScoringWorker;

impl ScoringWorker {
    pub fn enqueue(&self, _mr_id: i64) {}
}
