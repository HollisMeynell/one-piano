use super::{Event, Score, Target, MAX_FILE_BYTES};
use crate::state::{Pedal, FIRST_NOTE, LAST_NOTE};
use serde::{Deserialize, Serialize};

const MAX_EVENTS: usize = 50_000;
const MAX_DURATION_MS: u64 = 2 * 60 * 60 * 1000;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    pub(super) version: u64,
    pub(super) title: String,
    #[serde(rename = "durationMs")]
    pub(super) duration_ms: u64,
    pub(super) events: Vec<FileEvent>,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub(super) enum FileEvent {
    Key {
        note: u8,
        velocity: u8,
        #[serde(rename = "startMs")]
        start_ms: u64,
        #[serde(rename = "endMs")]
        end_ms: u64,
    },
    Pedal {
        pedal: Pedal,
        #[serde(rename = "startMs")]
        start_ms: u64,
        #[serde(rename = "endMs")]
        end_ms: u64,
    },
}

struct Interval {
    target: Target,
    start_ms: u64,
    end_ms: u64,
    velocity: u8,
}

impl FileEvent {
    fn into_interval(self) -> Interval {
        match self {
            Self::Key {
                note,
                velocity,
                start_ms,
                end_ms,
            } => Interval {
                target: Target::Key(note),
                start_ms,
                end_ms,
                velocity,
            },
            Self::Pedal {
                pedal,
                start_ms,
                end_ms,
            } => Interval {
                target: Target::Pedal(pedal),
                start_ms,
                end_ms,
                velocity: 0,
            },
        }
    }
}

pub(super) fn parse(bytes: &[u8]) -> Result<Score, String> {
    if bytes.is_empty() {
        return Err("JSON 不能为空".into());
    }
    if bytes.len() > MAX_FILE_BYTES {
        return Err("文件不能超过 4 MiB".into());
    }

    let file: File =
        serde_json::from_slice(bytes).map_err(|error| format!("JSON 无效: {error}"))?;
    let File {
        version,
        title,
        duration_ms,
        events,
    } = file;

    if version != 1 {
        return Err("version 必须为 1".into());
    }
    if title.trim().is_empty() || !(1..=120).contains(&title.chars().count()) {
        return Err("title 必须为 1 至 120 个 Unicode 字符且不能为纯空白".into());
    }
    if !(1..=MAX_DURATION_MS).contains(&duration_ms) {
        return Err("durationMs 必须为 1 至 7200000 的整数".into());
    }
    if events.is_empty() {
        return Err("events 不能为空".into());
    }
    if events.len() > MAX_EVENTS {
        return Err("events 不能超过 50000 个区间".into());
    }

    let mut intervals = Vec::with_capacity(events.len());
    for (index, event) in events.into_iter().enumerate() {
        let interval = event.into_interval();
        if interval.start_ms >= interval.end_ms || interval.end_ms > duration_ms {
            return Err(format!(
                "第 {} 个区间必须满足 0 <= startMs < endMs <= durationMs",
                index + 1
            ));
        }
        if let Target::Key(note) = interval.target {
            if !(FIRST_NOTE..=LAST_NOTE).contains(&note) {
                return Err(format!("第 {} 个事件的 note 必须为 21 至 108", index + 1));
            }
            if !(1..=127).contains(&interval.velocity) {
                return Err(format!(
                    "第 {} 个事件的 velocity 必须为 1 至 127",
                    index + 1
                ));
            }
        }
        intervals.push(interval);
    }

    intervals.sort_by_key(|interval| (interval.target, interval.start_ms));
    let mut previous: Option<(Target, u64)> = None;
    for interval in &intervals {
        if let Some((target, end_ms)) = previous {
            if target == interval.target && interval.start_ms < end_ms {
                return Err("同目标的区间不能重叠".into());
            }
        }
        previous = Some((interval.target, interval.end_ms));
    }

    let mut timeline = Vec::with_capacity(intervals.len() * 2);
    for interval in intervals {
        timeline.push(Event {
            at_ms: interval.start_ms,
            target: interval.target,
            down: true,
            velocity: interval.velocity,
        });
        timeline.push(Event {
            at_ms: interval.end_ms,
            target: interval.target,
            down: false,
            velocity: 0,
        });
    }
    timeline.sort_by_key(|event| (event.at_ms, event.down, event.target));

    Ok(Score::new(title, duration_ms, timeline))
}
