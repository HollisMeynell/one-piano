use crate::{
    midi::Command,
    state::{Model, Pedal, FIRST_NOTE, KEY_COUNT},
};
use std::sync::mpsc::Sender;
use tracing::warn;

pub struct MidiSync {
    commands: Sender<Command>,
    connected: bool,
    lights: bool,
    keys: [bool; KEY_COUNT],
    pedals: [bool; 3],
    colors: [u8; KEY_COUNT],
}

impl MidiSync {
    pub fn new(commands: Sender<Command>) -> Self {
        Self {
            commands,
            connected: false,
            lights: false,
            keys: [false; KEY_COUNT],
            pedals: [false; 3],
            colors: [0; KEY_COUNT],
        }
    }

    pub fn update(&mut self, model: &Model) {
        let connected_rise = model.connected() && !self.connected;
        let lights_rise = model.lights() && !self.lights;

        if !model.connected() {
            self.release_notes();
            self.release_pedals();
            self.colors.fill(0);
            self.connected = false;
            self.lights = false;
            return;
        }

        for index in 0..KEY_COUNT {
            let down = model.web_key(index);
            if down != self.keys[index] || (connected_rise && down) {
                let velocity = if down {
                    model.web_key_velocity(index, connected_rise)
                } else {
                    0
                };
                self.send(Command::Note {
                    note: FIRST_NOTE + index as u8,
                    down,
                    velocity,
                });
                self.keys[index] = down;
            }
        }

        for pedal in Pedal::ALL {
            let index = pedal.index();
            let down = model.web_pedal(pedal);
            if down != self.pedals[index] || (connected_rise && down) {
                self.send(Command::Pedal {
                    controller: pedal.controller(),
                    down,
                });
                self.pedals[index] = down;
            }
        }

        if !model.lights() {
            if self.lights {
                self.release_lights();
            }
        } else {
            for index in 0..KEY_COUNT {
                let color = model.light(index);
                if color != self.colors[index] || (lights_rise && color != 0) {
                    self.send(Command::Light {
                        note: FIRST_NOTE + index as u8,
                        color,
                    });
                    self.colors[index] = color;
                }
            }
        }

        self.connected = model.connected();
        self.lights = model.lights();
    }

    pub fn shutdown(&mut self, confirmed: Sender<()>) -> bool {
        self.release_notes();
        self.release_pedals();
        if self.lights {
            self.release_lights();
        }
        self.colors.fill(0);
        self.connected = false;
        self.lights = false;
        self.commands.send(Command::Shutdown(confirmed)).is_ok()
    }

    fn release_notes(&mut self) {
        if !self.connected {
            self.keys.fill(false);
            return;
        }
        for index in 0..KEY_COUNT {
            if self.keys[index] {
                self.send(Command::Note {
                    note: FIRST_NOTE + index as u8,
                    down: false,
                    velocity: 0,
                });
                self.keys[index] = false;
            }
        }
    }

    fn release_pedals(&mut self) {
        if !self.connected {
            self.pedals.fill(false);
            return;
        }
        for pedal in Pedal::ALL {
            let index = pedal.index();
            if self.pedals[index] {
                self.send(Command::Pedal {
                    controller: pedal.controller(),
                    down: false,
                });
                self.pedals[index] = false;
            }
        }
    }

    fn release_lights(&mut self) {
        if !self.connected || !self.lights {
            self.colors.fill(0);
            return;
        }
        for index in 0..KEY_COUNT {
            if self.colors[index] != 0 {
                self.send(Command::Light {
                    note: FIRST_NOTE + index as u8,
                    color: 0,
                });
                self.colors[index] = 0;
            }
        }
    }

    fn send(&self, command: Command) {
        if let Err(error) = self.commands.send(command) {
            warn!(%error, "无法发送 MIDI 指令");
        }
    }
}
