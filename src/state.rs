use crate::playback::{Action, Change, Snapshot};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const KEY_COUNT: usize = 88;
pub const FIRST_NOTE: u8 = 21;
pub const LAST_NOTE: u8 = 108;
pub const PLAYBACK_CLIENT: u64 = 0;
const MANUAL_VELOCITY: u8 = 80;

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ClientMessage {
    Key {
        note: u8,
        down: bool,
        velocity: Option<u8>,
    },
    Pedal {
        pedal: Pedal,
        down: bool,
    },
    Playback {
        #[serde(flatten)]
        action: Action,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Pedal {
    Soft,
    Sostenuto,
    Sustain,
}

impl Pedal {
    pub const ALL: [Self; 3] = [Self::Soft, Self::Sostenuto, Self::Sustain];

    pub const fn index(self) -> usize {
        match self {
            Self::Soft => 0,
            Self::Sostenuto => 1,
            Self::Sustain => 2,
        }
    }

    pub const fn controller(self) -> u8 {
        match self {
            Self::Soft => 0x43,
            Self::Sostenuto => 0x42,
            Self::Sustain => 0x40,
        }
    }

    pub const fn from_controller(controller: u8) -> Option<Self> {
        match controller {
            0x43 => Some(Self::Soft),
            0x42 => Some(Self::Sostenuto),
            0x40 => Some(Self::Sustain),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Web,
    Physical,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct KeyState {
    pub note: u8,
    pub source: Source,
    pub velocity: u8,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct PedalState {
    pub pedal: Pedal,
    pub source: Source,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct State {
    #[serde(rename = "type")]
    pub message_type: &'static str,
    pub connected: bool,
    pub lights: bool,
    pub keys: Vec<KeyState>,
    pub pedals: Vec<PedalState>,
    pub playback: Snapshot,
    pub recording: bool,
}

impl State {
    fn new(
        connected: bool,
        lights: bool,
        keys: Vec<KeyState>,
        pedals: Vec<PedalState>,
        playback: Snapshot,
    ) -> Self {
        Self {
            message_type: "state",
            connected,
            lights,
            keys,
            pedals,
            playback,
            recording: false,
        }
    }

    pub fn empty() -> Self {
        let playback = Snapshot {
            speed_percent: 100,
            ..Snapshot::default()
        };
        Self::new(false, false, Vec::new(), Vec::new(), playback)
    }
}

struct WebInput {
    keys: [bool; KEY_COUNT],
    key_velocities: [u8; KEY_COUNT],
    pedals: [bool; 3],
}

impl Default for WebInput {
    fn default() -> Self {
        Self {
            keys: [false; KEY_COUNT],
            key_velocities: [0; KEY_COUNT],
            pedals: [false; 3],
        }
    }
}

pub struct Model {
    connected: bool,
    lights: bool,
    clients: BTreeMap<u64, WebInput>,
    web_keys: [usize; KEY_COUNT],
    web_key_velocities: [u8; KEY_COUNT],
    web_pedals: [usize; 3],
    physical_keys: [[u8; KEY_COUNT]; 16],
    physical_pedals: [[bool; 3]; 16],
}

impl Default for Model {
    fn default() -> Self {
        Self {
            connected: false,
            lights: false,
            clients: BTreeMap::new(),
            web_keys: [0; KEY_COUNT],
            web_key_velocities: [0; KEY_COUNT],
            web_pedals: [0; 3],
            physical_keys: [[0; KEY_COUNT]; 16],
            physical_pedals: [[false; 3]; 16],
        }
    }
}

impl Model {
    pub fn connected(&self) -> bool {
        self.connected
    }

    pub fn lights(&self) -> bool {
        self.lights
    }

    pub fn set_status(&mut self, connected: bool, lights: bool) {
        self.connected = connected;
        self.lights = connected && lights;
        if !connected {
            self.clear_physical();
        }
    }

    pub fn web_input(&mut self, client_id: u64, input: ClientMessage) {
        match input {
            ClientMessage::Key {
                note,
                down,
                velocity,
            } => {
                self.key_input(client_id, note, down, velocity.unwrap_or(MANUAL_VELOCITY));
            }
            ClientMessage::Pedal { pedal, down } => {
                let index = pedal.index();
                let client = self.clients.entry(client_id).or_default();
                if client.pedals[index] == down {
                    return;
                }
                client.pedals[index] = down;
                if down {
                    self.web_pedals[index] += 1;
                } else {
                    self.web_pedals[index] -= 1;
                }
            }
            ClientMessage::Playback { .. } => {}
        }
    }

    pub fn playback_input(&mut self, change: Change) {
        match change {
            Change::Key {
                note,
                down,
                velocity,
            } => self.key_input(PLAYBACK_CLIENT, note, down, velocity),
            Change::Pedal { pedal, down } => {
                self.web_input(PLAYBACK_CLIENT, ClientMessage::Pedal { pedal, down });
            }
        }
    }

    fn key_input(&mut self, client_id: u64, note: u8, down: bool, velocity: u8) {
        let Some(index) = key_index(note) else {
            return;
        };
        if down && !(1..=127).contains(&velocity) {
            return;
        }
        let client = self.clients.entry(client_id).or_default();
        if client.keys[index] == down {
            return;
        }
        client.keys[index] = down;
        if down {
            client.key_velocities[index] = velocity;
            if self.web_keys[index] == 0 {
                self.web_key_velocities[index] = velocity;
            }
            self.web_keys[index] += 1;
        } else {
            client.key_velocities[index] = 0;
            self.web_keys[index] -= 1;
            if self.web_keys[index] == 0 {
                self.web_key_velocities[index] = 0;
            }
        }
    }

    pub fn remove_client(&mut self, client_id: u64) {
        let Some(client) = self.clients.remove(&client_id) else {
            return;
        };
        for (index, down) in client.keys.iter().enumerate() {
            if *down {
                self.web_keys[index] -= 1;
                if self.web_keys[index] == 0 {
                    self.web_key_velocities[index] = 0;
                }
            }
        }
        for (index, down) in client.pedals.iter().enumerate() {
            if *down {
                self.web_pedals[index] -= 1;
            }
        }
    }

    pub fn clear_clients(&mut self) {
        self.clients.clear();
        self.web_keys.fill(0);
        self.web_key_velocities.fill(0);
        self.web_pedals.fill(0);
    }

    pub fn clear_physical(&mut self) {
        for channel in &mut self.physical_keys {
            channel.fill(0);
        }
        for channel in &mut self.physical_pedals {
            channel.fill(false);
        }
    }

    pub fn physical_note(&mut self, channel: u8, note: u8, velocity: u8) {
        if !self.connected || channel >= 16 {
            return;
        }
        let Some(index) = key_index(note) else {
            return;
        };
        self.physical_keys[channel as usize][index] = velocity.min(127);
    }

    pub fn physical_pedal(&mut self, channel: u8, controller: u8, value: u8) {
        if !self.connected || channel >= 16 || value > 127 {
            return;
        }
        let Some(pedal) = Pedal::from_controller(controller) else {
            return;
        };
        self.physical_pedals[channel as usize][pedal.index()] = value >= 64;
    }

    pub fn state(&self, playback: Snapshot) -> State {
        let keys = (0..KEY_COUNT)
            .filter_map(|index| {
                self.key_source(index).map(|source| KeyState {
                    note: FIRST_NOTE + index as u8,
                    source,
                    velocity: self.key_velocity(index),
                })
            })
            .collect();
        let pedals = Pedal::ALL
            .iter()
            .filter_map(|pedal| {
                self.pedal_source(*pedal).map(|source| PedalState {
                    pedal: *pedal,
                    source,
                })
            })
            .collect();
        State::new(self.connected, self.lights, keys, pedals, playback)
    }

    pub fn web_key(&self, index: usize) -> bool {
        self.web_keys[index] > 0
    }

    pub fn web_key_velocity(&self, index: usize, reconnecting: bool) -> u8 {
        if !self.web_key(index) {
            return 0;
        }
        if reconnecting {
            if let Some(playback) = self.clients.get(&PLAYBACK_CLIENT) {
                if playback.keys[index] {
                    return playback.key_velocities[index];
                }
            }
            return self
                .clients
                .values()
                .find(|client| client.keys[index])
                .map_or(0, |client| client.key_velocities[index]);
        }
        self.web_key_velocities[index]
    }

    pub fn web_pedal(&self, pedal: Pedal) -> bool {
        self.web_pedals[pedal.index()] > 0
    }

    pub fn light(&self, index: usize) -> u8 {
        match self.key_source(index) {
            Some(Source::Physical) => 2,
            Some(Source::Web) => 1,
            None => 0,
        }
    }

    pub fn key_velocity(&self, index: usize) -> u8 {
        self.physical_keys
            .iter()
            .map(|channel| channel[index])
            .find(|&velocity| velocity != 0)
            .unwrap_or(self.web_key_velocities[index])
    }

    fn key_source(&self, index: usize) -> Option<Source> {
        if self.physical_keys.iter().any(|channel| channel[index] != 0) {
            Some(Source::Physical)
        } else if self.web_key(index) {
            Some(Source::Web)
        } else {
            None
        }
    }

    pub fn pedal_source(&self, pedal: Pedal) -> Option<Source> {
        let index = pedal.index();
        if self.physical_pedals.iter().any(|channel| channel[index]) {
            Some(Source::Physical)
        } else if self.web_pedal(pedal) {
            Some(Source::Web)
        } else {
            None
        }
    }
}

pub fn key_index(note: u8) -> Option<usize> {
    (FIRST_NOTE..=LAST_NOTE)
        .contains(&note)
        .then(|| (note - FIRST_NOTE) as usize)
}
