mod player;
mod recording;
mod validation;

pub use recording::Recording;
pub use validation::File as RecordingFile;

pub use player::Player;

use crate::state::Pedal;
use serde::{Deserialize, Serialize};

pub const MAX_FILE_BYTES: usize = 4 * 1024 * 1024;

pub fn parse(bytes: &[u8]) -> Result<Score, String> {
    validation::parse(bytes)
}

#[derive(Clone, Debug)]
pub struct Score {
    pub title: String,
    pub duration_ms: u64,
    pub(crate) events: Vec<Event>,
}

impl Score {
    fn new(title: String, duration_ms: u64, events: Vec<Event>) -> Self {
        Self {
            title,
            duration_ms,
            events,
        }
    }
}

#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(
    tag = "action",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
pub enum Action {
    Play,
    Pause,
    Resume,
    Stop,
    Seek { position_ms: u64 },
    Speed { speed_percent: u16 },
    Loop { range: Option<LoopRange> },
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LoopRange {
    pub start_ms: u64,
    pub end_ms: u64,
}

#[derive(Default, Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    #[default]
    Empty,
    Ready,
    Playing,
    Paused,
    Finished,
}

#[derive(Default, Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub title: String,
    pub status: Status,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub speed_percent: u16,
    pub loop_range: Option<LoopRange>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Key { note: u8, down: bool, velocity: u8 },
    Pedal { pedal: Pedal, down: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Target {
    Key(u8),
    Pedal(Pedal),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Event {
    pub at_ms: u64,
    pub target: Target,
    pub down: bool,
    pub velocity: u8,
}
