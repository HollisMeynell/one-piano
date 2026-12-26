use super::{Action, Change, Event, LoopRange, Score, Snapshot, Status, Target};
use crate::state::{key_index, Pedal, FIRST_NOTE, KEY_COUNT};
use std::time::{Duration, Instant};

const PROGRESS_INTERVAL: Duration = Duration::from_millis(250);

pub struct Player {
    score: Option<Score>,
    status: Status,
    offset_ms: u64,
    speed_percent: u16,
    loop_range: Option<LoopRange>,
    started_at: Option<Instant>,
    next_event: usize,
    next_progress: Option<Instant>,
    held_keys: [Option<u8>; KEY_COUNT],
    held_pedals: [bool; 3],
    paused_keys: [Option<u8>; KEY_COUNT],
    paused_pedals: [bool; 3],
    changes: Vec<Change>,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            score: None,
            status: Status::Empty,
            offset_ms: 0,
            speed_percent: 100,
            loop_range: None,
            started_at: None,
            next_event: 0,
            next_progress: None,
            held_keys: [None; KEY_COUNT],
            held_pedals: [false; 3],
            paused_keys: [None; KEY_COUNT],
            paused_pedals: [false; 3],
            changes: Vec::new(),
        }
    }
}

impl Player {
    pub fn load(&mut self, score: Score) {
        self.release_held();
        self.score = Some(score);
        self.speed_percent = 100;
        self.loop_range = None;
        self.status = Status::Ready;
        self.offset_ms = 0;
        self.started_at = None;
        self.next_event = 0;
        self.next_progress = None;
        self.clear_suspended();
    }

    pub fn control(&mut self, action: Action, now: Instant) {
        self.advance(now);
        match action {
            Action::Play if self.score.is_some() => {
                let start = if self.status == Status::Ready {
                    self.offset_ms
                } else {
                    self.loop_range.map_or(0, |range| range.start_ms)
                };
                self.status = Status::Playing;
                self.seek(start, now);
            }
            Action::Seek { position_ms } if self.score.is_some() => {
                if self
                    .loop_range
                    .is_some_and(|r| !(r.start_ms..r.end_ms).contains(&position_ms))
                {
                    self.loop_range = None;
                }
                self.seek(position_ms, now);
            }
            Action::Speed { speed_percent } if (25..=200).contains(&speed_percent) => {
                if self.status == Status::Playing {
                    self.offset_ms = self.position_at(now);
                    self.started_at = Some(now);
                    self.update_progress(now);
                }
                self.speed_percent = speed_percent;
            }
            Action::Loop { range } => {
                if let Some(r) = range {
                    let duration = self.score.as_ref().map_or(0, |s| s.duration_ms);
                    if r.end_ms > duration || r.end_ms.saturating_sub(r.start_ms) < 100 {
                        return;
                    }
                    self.seek(r.start_ms, now);
                }
                self.loop_range = range;
            }
            Action::Pause if self.status == Status::Playing => {
                self.offset_ms = self.position_at(now);
                self.paused_keys = self.held_keys;
                self.paused_pedals = self.held_pedals;
                self.release_held();
                self.status = Status::Paused;
                self.started_at = None;
                self.next_progress = None;
            }
            Action::Resume if self.status == Status::Paused => {
                self.status = Status::Playing;
                self.started_at = Some(now);
                self.restore_held();
                self.update_progress(now);
            }
            Action::Stop if self.score.is_some() => {
                self.release_held();
                self.clear_suspended();
                self.status = Status::Ready;
                self.offset_ms = 0;
                self.loop_range = None;
                self.started_at = None;
                self.next_event = 0;
                self.next_progress = None;
            }
            _ => {}
        }
    }

    fn seek(&mut self, position_ms: u64, now: Instant) {
        self.release_held();
        self.clear_suspended();
        let Some(score) = &self.score else { return };
        self.offset_ms = position_ms.min(score.duration_ms);
        self.next_event = score
            .events
            .partition_point(|event| event.at_ms <= self.offset_ms);
        if self.offset_ms == score.duration_ms {
            self.status = Status::Finished;
            self.started_at = None;
            self.next_progress = None;
            return;
        }
        if matches!(self.status, Status::Finished | Status::Ready) {
            self.status = Status::Ready;
            return;
        }
        for event in &score.events[..self.next_event] {
            match event.target {
                Target::Key(note) => {
                    self.paused_keys[(note - FIRST_NOTE) as usize] =
                        event.down.then_some(event.velocity);
                }
                Target::Pedal(pedal) => self.paused_pedals[pedal.index()] = event.down,
            }
        }
        if self.status == Status::Playing {
            self.started_at = Some(now);
            self.restore_held();
            self.update_progress(now);
        }
    }

    pub fn advance(&mut self, now: Instant) {
        if self.status != Status::Playing {
            return;
        }

        let position_ms = self.position_at(now);
        if let Some(range) = self.loop_range {
            if position_ms >= range.end_ms {
                let overshoot = (position_ms - range.end_ms) % (range.end_ms - range.start_ms);
                self.seek(range.start_ms + overshoot, now);
                return;
            }
        }
        while let Some(event) = self
            .score
            .as_ref()
            .and_then(|score| score.events.get(self.next_event))
            .copied()
        {
            if event.at_ms > position_ms {
                break;
            }
            self.apply_event(event);
            self.next_event += 1;
        }

        let duration_ms = self.score.as_ref().map_or(0, |score| score.duration_ms);
        if position_ms >= duration_ms {
            self.release_held();
            self.clear_suspended();
            self.status = Status::Finished;
            self.offset_ms = duration_ms;
            self.started_at = None;
            self.next_event = self.score.as_ref().map_or(0, |score| score.events.len());
            self.next_progress = None;
        } else {
            self.update_progress(now);
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        if self.status != Status::Playing {
            return None;
        }
        let score = self.score.as_ref()?;
        let event_deadline = score
            .events
            .get(self.next_event)
            .and_then(|event| self.deadline_for(event.at_ms));
        let end_deadline =
            self.deadline_for(self.loop_range.map_or(score.duration_ms, |r| r.end_ms));
        [event_deadline, end_deadline, self.next_progress]
            .into_iter()
            .flatten()
            .min()
    }

    pub fn snapshot(&self, now: Instant) -> Snapshot {
        let (title, duration_ms) = self
            .score
            .as_ref()
            .map(|score| (score.title.clone(), score.duration_ms))
            .unwrap_or_default();
        let position_ms = self.position_at(now).min(duration_ms);
        let status = if self.status == Status::Playing
            && self.loop_range.is_none()
            && position_ms >= duration_ms
        {
            Status::Finished
        } else {
            self.status
        };
        Snapshot {
            title,
            status,
            position_ms,
            duration_ms,
            speed_percent: self.speed_percent,
            loop_range: self.loop_range,
        }
    }

    pub fn take_changes(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.changes)
    }

    fn position_at(&self, now: Instant) -> u64 {
        if self.status != Status::Playing {
            return self.offset_ms;
        }
        let elapsed = self
            .started_at
            .map(|started| now.saturating_duration_since(started).as_nanos())
            .unwrap_or(0);
        let scaled_ms = elapsed * u128::from(self.speed_percent) / 100_000_000;
        self.offset_ms
            .saturating_add(u64::try_from(scaled_ms).unwrap_or(u64::MAX))
    }

    fn deadline_for(&self, position_ms: u64) -> Option<Instant> {
        let delta = u128::from(position_ms.saturating_sub(self.offset_ms));
        let nanos = (delta * 100_000_000).div_ceil(u128::from(self.speed_percent));
        self.started_at?
            .checked_add(Duration::from_nanos(nanos.try_into().ok()?))
    }

    fn update_progress(&mut self, now: Instant) {
        self.next_progress = self
            .started_at
            .and_then(|started| next_progress_at(started, now));
    }

    fn apply_event(&mut self, event: Event) {
        match event.target {
            Target::Key(note) => {
                let index = key_index(note).expect("已校验的音高必须位于 21 至 108");
                if event.down {
                    self.held_keys[index] = Some(event.velocity);
                    self.changes.push(Change::Key {
                        note,
                        down: true,
                        velocity: event.velocity,
                    });
                } else if self.held_keys[index].take().is_some() {
                    self.changes.push(Change::Key {
                        note,
                        down: false,
                        velocity: 0,
                    });
                }
            }
            Target::Pedal(pedal) => {
                if event.down {
                    self.held_pedals[pedal.index()] = true;
                    self.changes.push(Change::Pedal { pedal, down: true });
                } else if std::mem::take(&mut self.held_pedals[pedal.index()]) {
                    self.changes.push(Change::Pedal { pedal, down: false });
                }
            }
        }
    }

    fn release_held(&mut self) {
        for (index, held) in self.held_keys.iter_mut().enumerate() {
            if held.take().is_some() {
                self.changes.push(Change::Key {
                    note: FIRST_NOTE + index as u8,
                    down: false,
                    velocity: 0,
                });
            }
        }
        for (index, pedal) in Pedal::ALL.into_iter().enumerate() {
            if std::mem::take(&mut self.held_pedals[index]) {
                self.changes.push(Change::Pedal { pedal, down: false });
            }
        }
    }

    fn restore_held(&mut self) {
        for (index, held) in self.paused_keys.iter_mut().enumerate() {
            if let Some(velocity) = held.take() {
                self.held_keys[index] = Some(velocity);
                self.changes.push(Change::Key {
                    note: FIRST_NOTE + index as u8,
                    down: true,
                    velocity,
                });
            }
        }
        for (index, pedal) in Pedal::ALL.into_iter().enumerate() {
            if std::mem::take(&mut self.paused_pedals[index]) {
                self.held_pedals[index] = true;
                self.changes.push(Change::Pedal { pedal, down: true });
            }
        }
    }

    fn clear_suspended(&mut self) {
        self.paused_keys = [None; KEY_COUNT];
        self.paused_pedals = [false; 3];
    }
}

fn next_progress_at(started: Instant, now: Instant) -> Option<Instant> {
    let elapsed = now.saturating_duration_since(started).as_nanos();
    let interval = PROGRESS_INTERVAL.as_nanos();
    let ticks = elapsed / interval + 1;
    let nanos = u64::try_from(ticks.checked_mul(interval)?).ok()?;
    started.checked_add(Duration::from_nanos(nanos))
}
