use std::time::{Duration, Instant};

pub const CONNECT: &[u8] = &[0xF0, 0x00, 0x20, 0x2B, 0x69, 0x00, 0x00, 0x55, 0x79, 0xF7];
pub const DISCONNECT: &[u8] = &[0xF0, 0x00, 0x20, 0x2B, 0x69, 0x00, 0x01, 0x55, 0x79, 0xF7];
pub const CALIBRATION_QUERY: &[u8] = &[0xF0, 0x00, 0x20, 0x2B, 0x69, 0x41, 0x01, 0x00, 0xF7];
pub const STATIC_QUERY: &[u8] = &[0xF0, 0x00, 0x20, 0x2B, 0x69, 0x01, 0x00, 0x00, 0xF7];
pub const ALL_LIGHTS_OFF: &[u8] = &[0xF0, 0x00, 0x20, 0x2B, 0x69, 0x16, 0x02, 0x00, 0xF7];
const MANUFACTURER: &[u8] = &[0x00, 0x20, 0x2B, 0x69];
const MAX_SYSEX_BYTES: usize = 512;

#[derive(Clone, Copy, Debug)]
pub enum Handshake {
    Connect { attempts: u8, retry_at: Instant },
    Calibration { query_at: Instant },
    Static { attempts: u8, deadline: Instant },
    EnablingLights,
    Ready,
    Degraded,
}

impl Handshake {
    pub fn new(now: Instant) -> Self {
        Self::Connect {
            attempts: 0,
            retry_at: now,
        }
    }
}

#[derive(Clone, Copy)]
pub enum SentAction {
    None,
    ConnectRequest,
    CalibrationQuery,
    ReadyLights(u64),
    Light { index: u8, color: u8 },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OutputTarget {
    Note(u8),
    Pedal(u8),
    Other,
}

#[derive(Clone, Copy)]
pub struct OutgoingMessage {
    pub bytes: [u8; 12],
    pub len: usize,
    pub wait: Duration,
    pub action: SentAction,
    pub release: bool,
    pub target: OutputTarget,
}

impl OutgoingMessage {
    fn new(bytes: &[u8], wait_ms: u64, action: SentAction) -> Self {
        let mut data = [0; 12];
        data[..bytes.len()].copy_from_slice(bytes);
        Self {
            bytes: data,
            len: bytes.len(),
            wait: Duration::from_millis(wait_ms),
            action,
            release: false,
            target: OutputTarget::Other,
        }
    }

    pub fn control(bytes: &[u8], wait_ms: u64, action: SentAction) -> Self {
        Self::new(bytes, wait_ms, action)
    }

    pub fn note(note: u8, down: bool, velocity: u8) -> Self {
        let bytes = [if down { 0x90 } else { 0x80 }, note, if down { velocity } else { 0 }];
        let mut message = Self::new(&bytes, 5, SentAction::None);
        message.release = !down;
        message.target = OutputTarget::Note(note);
        message
    }

    pub fn pedal(controller: u8, down: bool) -> Self {
        let bytes = [0xB0, controller, if down { 0x7F } else { 0x00 }];
        let mut message = Self::new(&bytes, 5, SentAction::None);
        message.release = !down;
        message.target = OutputTarget::Pedal(controller);
        message
    }

    pub fn light(index: u8, color: u8) -> Self {
        let bytes = [0xA2, index, color];
        Self::new(&bytes, 5, SentAction::Light { index, color })
    }

    pub fn data(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

pub enum MidiMessage {
    Data([u8; 3]),
    SysEx(Vec<u8>),
    Realtime(u8),
}

#[derive(Default)]
pub struct MidiParser {
    running_status: Option<u8>,
    data: [u8; 3],
    data_len: usize,
    data_pos: usize,
    sysex: Option<Vec<u8>>,
    discard_sysex: bool,
}

impl MidiParser {
    pub fn push(&mut self, byte: u8) -> Option<MidiMessage> {
        if is_realtime(byte) {
            return Some(MidiMessage::Realtime(byte));
        }

        if let Some(mut frame) = self.sysex.take() {
            if byte == 0xF7 {
                if frame.len() < 6
                    || &frame[1..5] != MANUFACTURER
                    || !frame[5..].iter().all(|b| b & 0x80 == 0)
                {
                    return None;
                }
                frame.push(byte);
                return Some(MidiMessage::SysEx(frame));
            }
            if byte & 0x80 != 0 {
                self.running_status = None;
                self.data_len = 0;
                self.data_pos = 0;
                return self.push(byte);
            }
            if frame.len() < MAX_SYSEX_BYTES - 1 {
                frame.push(byte);
                self.sysex = Some(frame);
            } else {
                self.discard_sysex = true;
            }
            return None;
        }

        if self.discard_sysex {
            if byte == 0xF7 {
                self.discard_sysex = false;
            } else if byte & 0x80 != 0 {
                self.discard_sysex = false;
                self.running_status = None;
                self.data_len = 0;
                self.data_pos = 0;
                return self.push(byte);
            }
            return None;
        }

        if byte & 0x80 != 0 {
            self.data_len = 0;
            self.data_pos = 0;
            match byte {
                0xF0 => {
                    self.running_status = None;
                    self.sysex = Some(vec![0xF0]);
                }
                0x80..=0xEF => {
                    self.running_status = Some(byte);
                    self.start_message(byte);
                }
                0xF1 | 0xF2 | 0xF3 => {
                    self.running_status = None;
                    self.start_message(byte);
                }
                0xF4 | 0xF5 | 0xF6 | 0xF7 => self.running_status = None,
                _ => {}
            }
            return None;
        }

        if self.data_len == 0 {
            let status = self.running_status?;
            self.start_message(status);
        }
        self.data[self.data_pos] = byte;
        self.data_pos += 1;
        if self.data_pos == self.data_len {
            let message = self.data;
            self.data_len = 0;
            self.data_pos = 0;
            return Some(MidiMessage::Data(message));
        }
        None
    }

    fn start_message(&mut self, status: u8) {
        self.data = [status, 0, 0];
        self.data_pos = 1;
        self.data_len = match status {
            0x80..=0xBF | 0xE0..=0xEF | 0xF2 => 3,
            0xC0..=0xDF | 0xF1 | 0xF3 => 2,
            _ => 0,
        };
    }
}

fn is_realtime(byte: u8) -> bool {
    byte >= 0xF8
}

fn vendor_payload(frame: &[u8]) -> Option<&[u8]> {
    if frame.len() < 7
        || frame.first() != Some(&0xF0)
        || frame.last() != Some(&0xF7)
        || &frame[1..5] != MANUFACTURER
        || !frame[5..frame.len() - 1].iter().all(|b| b & 0x80 == 0)
    {
        return None;
    }
    Some(&frame[5..frame.len() - 1])
}

pub fn connect_response(frame: &[u8]) -> bool {
    vendor_payload(frame)
        .map(|payload| payload.len() >= 4 && payload[..4] == [0x40, 0x00, 0x61, 0x33])
        .unwrap_or(false)
}

pub fn calibration_state(frame: &[u8]) -> Option<u8> {
    let payload = vendor_payload(frame)?;
    if payload.len() >= 3 && payload[..2] == [0x71, 0x00] && payload[2] <= 1 {
        Some(payload[2])
    } else {
        None
    }
}

pub fn static_device_name(frame: &[u8]) -> Option<String> {
    let payload = vendor_payload(frame)?;
    if payload.len() < 16 || payload[..2] != [0x41, 0x00] {
        return None;
    }

    let name_len = payload[6] as usize;
    if name_len == 0 || payload.len() < 16 + name_len {
        return None;
    }

    let name_end = 7 + name_len;
    let raw_name = &payload[7..name_end];
    let last_character = raw_name.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1);
    let name = std::str::from_utf8(&raw_name[..last_character]).ok()?.trim();
    if name.is_empty() || name.chars().any(|c| c.is_control()) {
        return None;
    }

    let versions = &payload[name_end..name_end + 9];
    if !versions.iter().all(|byte| *byte < 128) {
        return None;
    }
    Some(name.to_owned())
}
