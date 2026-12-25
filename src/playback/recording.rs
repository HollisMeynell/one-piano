use super::{validation::FileEvent, RecordingFile};
use crate::state::{Model, Pedal, FIRST_NOTE, KEY_COUNT};
use std::time::Instant;

#[derive(Clone, Copy, Default)]
struct Track {
    velocity: u8,
    // 按下时为起点，松开后为下一次按下的最早时间。
    at: u64,
}

pub struct Recording {
    start: Instant,
    tracks: [Track; KEY_COUNT + 3],
    events: Vec<FileEvent>,
}

impl Recording {
    pub fn new(start: Instant) -> Self {
        Self {
            start,
            tracks: [Track::default(); KEY_COUNT + 3],
            events: Vec::new(),
        }
    }

    pub fn capture(&mut self, model: &Model, now: Instant) {
        let ms = now.duration_since(self.start).as_millis() as u64;
        for index in 0..KEY_COUNT {
            self.update(index, model.key_velocity(index), ms);
        }
        for pedal in Pedal::ALL {
            self.update(
                KEY_COUNT + pedal.index(),
                model.pedal_source(pedal).is_some() as u8,
                ms,
            );
        }
    }

    fn update(&mut self, index: usize, velocity: u8, ms: u64) {
        let track = &mut self.tracks[index];
        if (track.velocity == 0) == (velocity == 0) {
            return;
        }
        if velocity != 0 {
            track.at = ms.max(track.at);
        } else {
            let start_ms = track.at;
            let end_ms = ms.max(start_ms + 1);
            self.events.push(if index < KEY_COUNT {
                FileEvent::Key {
                    note: FIRST_NOTE + index as u8,
                    velocity: track.velocity,
                    start_ms,
                    end_ms,
                }
            } else {
                FileEvent::Pedal {
                    pedal: Pedal::ALL[index - KEY_COUNT],
                    start_ms,
                    end_ms,
                }
            });
            track.at = end_ms;
        }
        track.velocity = velocity;
    }

    pub fn finish(mut self, now: Instant) -> RecordingFile {
        let ms = now.duration_since(self.start).as_millis() as u64;
        let mut duration_ms = ms.max(1);
        for index in 0..self.tracks.len() {
            self.update(index, 0, ms);
            duration_ms = duration_ms.max(self.tracks[index].at);
        }
        RecordingFile {
            version: 1,
            title: "钢琴录制".into(),
            duration_ms,
            events: self.events,
        }
    }
}
