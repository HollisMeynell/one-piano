use crate::{
    midi::{Command, Event},
    playback::{Action as PlaybackAction, Player, Score},
    state::{ClientMessage, Model, State, PLAYBACK_CLIENT},
    sync::MidiSync,
};
use std::{sync::mpsc::Sender, time::Instant};
use tokio::sync::{mpsc, oneshot, watch};
use tracing::info;

enum Action {
    Connect {
        reply: oneshot::Sender<u64>,
    },
    Input {
        client_id: u64,
        input: ClientMessage,
    },
    Disconnect {
        client_id: u64,
    },
    LoadPlayback {
        score: Score,
        reply: oneshot::Sender<Result<(String, u64), String>>,
    },
    Midi(Event),
    Shutdown {
        done: oneshot::Sender<Result<(), &'static str>>,
    },
}

#[derive(Clone)]
pub struct App {
    actions: mpsc::UnboundedSender<Action>,
    states: watch::Receiver<State>,
    shutdown: watch::Sender<bool>,
}

impl App {
    pub fn start(midi_commands: Sender<Command>) -> Self {
        let (actions, receiver) = mpsc::unbounded_channel();
        let (states, state_receiver) = watch::channel(State::empty());
        let (shutdown, _) = watch::channel(false);
        let actor = Actor {
            actions: receiver,
            states,
            published: State::empty(),
            model: Model::default(),
            midi: MidiSync::new(midi_commands),
            player: Player::default(),
            connected_clients: 0,
            next_client_id: 1,
        };
        tokio::spawn(actor.run());
        Self {
            actions,
            states: state_receiver,
            shutdown,
        }
    }

    pub fn state(&self) -> State {
        self.states.borrow().clone()
    }

    pub async fn load_playback(&self, score: Score) -> Result<(String, u64), String> {
        let (reply, receiver) = oneshot::channel();
        self.actions
            .send(Action::LoadPlayback { score, reply })
            .map_err(|_| "状态服务已停止".to_owned())?;
        receiver.await.map_err(|_| "状态服务已停止".to_owned())?
    }

    pub async fn connect(&self) -> Option<Connection> {
        let (reply, receiver) = oneshot::channel();
        self.actions.send(Action::Connect { reply }).ok()?;
        let id = receiver.await.ok()?;
        Some(Connection {
            id,
            app: self.clone(),
            states: self.states.clone(),
            shutdown: self.subscribe_shutdown(),
        })
    }

    pub fn subscribe_shutdown(&self) -> watch::Receiver<bool> {
        self.shutdown.subscribe()
    }

    pub fn begin_shutdown(&self) {
        self.shutdown.send_replace(true);
    }

    pub async fn shutdown(&self) -> Result<(), &'static str> {
        self.begin_shutdown();
        let (done, receiver) = oneshot::channel();
        self.actions
            .send(Action::Shutdown { done })
            .map_err(|_| "状态服务已停止")?;
        receiver.await.map_err(|_| "未收到 MIDI 停服确认")?
    }

    fn apply(&self, client_id: u64, input: ClientMessage) -> bool {
        self.actions
            .send(Action::Input { client_id, input })
            .is_ok()
    }
}

pub struct Connection {
    pub id: u64,
    app: App,
    pub states: watch::Receiver<State>,
    pub shutdown: watch::Receiver<bool>,
}

impl Connection {
    pub fn snapshot(&mut self) -> State {
        self.states.borrow_and_update().clone()
    }

    pub fn apply(&self, input: ClientMessage) -> bool {
        self.app.apply(self.id, input)
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let _ = self
            .app
            .actions
            .send(Action::Disconnect { client_id: self.id });
    }
}

pub async fn forward_midi(app: App, mut events: mpsc::UnboundedReceiver<Event>) {
    while let Some(event) = events.recv().await {
        // 设备层可能以接收端关闭判定退出, 停服时必须继续排空事件.
        let _ = app.actions.send(Action::Midi(event));
    }
}

struct Actor {
    actions: mpsc::UnboundedReceiver<Action>,
    states: watch::Sender<State>,
    published: State,
    model: Model,
    midi: MidiSync,
    player: Player,
    connected_clients: usize,
    next_client_id: u64,
}

impl Actor {
    async fn run(mut self) {
        loop {
            let Some(deadline) = self.player.deadline() else {
                let Some(action) = self.actions.recv().await else {
                    break;
                };
                if !self.handle(action) {
                    break;
                }
                continue;
            };
            tokio::select! {
                biased;
                _ = tokio::time::sleep_until(deadline.into()) => {
                    let now = Instant::now();
                    self.advance_playback(now);
                    self.publish(now);
                }
                action = self.actions.recv() => {
                    let Some(action) = action else {
                        break;
                    };
                    if !self.handle(action) {
                        break;
                    }
                }
            }
        }
    }

    fn handle(&mut self, action: Action) -> bool {
        let now = Instant::now();
        self.advance_playback(now);
        match action {
            Action::Connect { reply } => {
                let client_id = self.next_client_id;
                self.next_client_id += 1;
                if reply.send(client_id).is_ok() {
                    self.connected_clients += 1;
                }
            }
            Action::Input { client_id, input } => match input {
                ClientMessage::Playback { action } => {
                    if matches!(action, PlaybackAction::Stop) {
                        self.stop_playback(now);
                    } else {
                        self.player.control(action, now);
                        self.apply_playback_changes();
                    }
                }
                input => self.model.web_input(client_id, input),
            },
            Action::Disconnect { client_id } => {
                self.model.remove_client(client_id);
                self.connected_clients = self.connected_clients.saturating_sub(1);
                if self.connected_clients == 0 {
                    self.stop_playback(now);
                }
            }
            Action::LoadPlayback { score, reply } => {
                let result = (score.title.clone(), score.duration_ms);
                self.stop_playback(now);
                self.player.load(score);
                self.apply_playback_changes();
                self.midi.update(&self.model);
                self.publish(now);
                let _ = reply.send(Ok(result));
                return true;
            }
            Action::Midi(event) => match event {
                Event::Status { connected, lights } => {
                    if self.model.connected() != connected || self.model.lights() != lights {
                        info!(connected, lights, "MIDI 状态变化");
                    }
                    self.model.set_status(connected, lights);
                }
                Event::Note {
                    channel,
                    note,
                    down,
                    ..
                } => {
                    self.model.physical_note(channel, note, down);
                }
                Event::Pedal {
                    channel,
                    controller,
                    value,
                } => {
                    self.model.physical_pedal(channel, controller, value);
                }
            },
            Action::Shutdown { done } => {
                self.connected_clients = 0;
                self.stop_playback(now);
                self.model.clear_clients();
                self.model.clear_physical();
                self.publish(now);
                let (confirmed, receiver) = std::sync::mpsc::channel();
                if self.midi.shutdown(confirmed) {
                    let waiter = tokio::task::spawn_blocking(move || receiver.recv().is_ok());
                    tokio::spawn(async move {
                        let result = match waiter.await {
                            Ok(true) => Ok(()),
                            _ => Err("未收到 MIDI 停服确认"),
                        };
                        let _ = done.send(result);
                    });
                } else {
                    let _ = done.send(Err("MIDI 指令服务已停止"));
                }
                return false;
            }
        }
        self.publish(now);
        self.midi.update(&self.model);
        true
    }

    fn apply_playback_changes(&mut self) {
        for change in self.player.take_changes() {
            self.model.playback_input(change);
            self.midi.update(&self.model);
        }
    }

    fn advance_playback(&mut self, now: Instant) {
        self.player.advance(now);
        self.apply_playback_changes();
    }

    fn stop_playback(&mut self, now: Instant) {
        self.player.control(PlaybackAction::Stop, now);
        self.apply_playback_changes();
        self.model.remove_client(PLAYBACK_CLIENT);
        self.midi.update(&self.model);
    }

    fn publish(&mut self, now: Instant) {
        let next = self.model.state(self.player.snapshot(now));
        if next != self.published {
            self.states.send_replace(next.clone());
            self.published = next;
        }
    }
}
