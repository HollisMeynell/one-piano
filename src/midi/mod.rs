mod ports;
mod protocol;

use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use ports::{MidiPorts, PortSelector};
use protocol::{
    Handshake, MidiMessage, MidiParser, OutgoingMessage, OutputTarget, SentAction,
    ALL_LIGHTS_OFF, CALIBRATION_QUERY, CONNECT, DISCONNECT, STATIC_QUERY,
};
use std::collections::VecDeque;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, Sender, SyncSender},
    Arc,
};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy)]
pub enum Event {
    Status { connected: bool, lights: bool },
    Note { channel: u8, note: u8, velocity: u8, down: bool },
    Pedal { channel: u8, controller: u8, value: u8 },
}

#[derive(Debug)]
pub enum Command {
    Note { note: u8, down: bool, velocity: u8 },
    Pedal { controller: u8, down: bool },
    Light { note: u8, color: u8 },
    Shutdown(std::sync::mpsc::Sender<()>),
}

pub fn start(events: tokio::sync::mpsc::UnboundedSender<Event>) -> std::sync::mpsc::Sender<Command> {
    let (commands, receiver) = mpsc::channel();
    thread::Builder::new()
        .name("piano-midi".to_owned())
        .spawn(move || worker(events, receiver))
        .expect("failed to start MIDI thread");
    commands
}

const POLL_INTERVAL: Duration = Duration::from_millis(5);
const RECONNECT_INTERVAL: Duration = Duration::from_secs(1);
const PORT_CHECK_INTERVAL: Duration = Duration::from_secs(1);
const STATIC_TIMEOUT: Duration = Duration::from_millis(300);
const PEDALS: [u8; 3] = [0x40, 0x42, 0x43];
const CALLBACK_BYTES: usize = 256;
const CALLBACK_PACKETS: usize = 256;
const MAX_PENDING_ACTIONS: usize = 100;
const MAX_COMMAND_BATCH: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq)]
struct DeviceStatus {
    connected: bool,
    lights: bool,
}

struct StatusReporter {
    events: tokio::sync::mpsc::UnboundedSender<Event>,
    last: DeviceStatus,
}

impl StatusReporter {
    fn new(events: tokio::sync::mpsc::UnboundedSender<Event>) -> Self {
        Self {
            events,
            last: DeviceStatus {
                connected: false,
                lights: false,
            },
        }
    }

    fn send(&self, event: Event) -> bool {
        self.events.send(event).is_ok()
    }

    fn update(&mut self, connected: bool, lights: bool) -> bool {
        let status = DeviceStatus { connected, lights };
        if status == self.last {
            return true;
        }
        if !self.send(Event::Status { connected, lights }) {
            return false;
        }
        self.last = status;
        true
    }

    fn closed(&self) -> bool {
        self.events.is_closed()
    }
}

struct InputPacket {
    bytes: [u8; CALLBACK_BYTES],
    len: usize,
    handshake_allowed: bool,
}

struct InputControl {
    active: AtomicBool,
    failed: AtomicBool,
    overflow: AtomicBool,
    handshake_allowed: AtomicBool,
}

struct InputCallback {
    packets: SyncSender<InputPacket>,
    control: Arc<InputControl>,
}

fn receive_input(_: u64, bytes: &[u8], callback: &mut InputCallback) {
    let control = &callback.control;
    if !control.active.load(Ordering::Acquire) {
        return;
    }
    if bytes.is_empty() {
        control.failed.store(true, Ordering::Release);
        return;
    }

    for chunk in bytes.chunks(CALLBACK_BYTES) {
        let mut packet = InputPacket {
            bytes: [0; CALLBACK_BYTES],
            len: chunk.len(),
            handshake_allowed: control.handshake_allowed.load(Ordering::Acquire),
        };
        packet.bytes[..chunk.len()].copy_from_slice(chunk);
        if callback.packets.try_send(packet).is_err() {
            control.overflow.store(true, Ordering::Release);
            return;
        }
    }
}

struct Connection {
    generation: u64,
    selector: PortSelector,
    probe_in: MidiInput,
    probe_out: MidiOutput,
    input_connection: Option<MidiInputConnection<InputCallback>>,
    output_connection: Option<MidiOutputConnection>,
    input_name: String,
    output_name: String,
    input_id: String,
    output_id: String,
    packets: Receiver<InputPacket>,
    input_control: Arc<InputControl>,
    parser: MidiParser,
    handshake: Handshake,
    control_queue: VecDeque<OutgoingMessage>,
    app_queue: VecDeque<OutgoingMessage>,
    next_send: Instant,
    next_port_check: Instant,
    calibration_queried: bool,
    lights_ready: bool,
    desired_lights: [u8; 88],
    sent_lights: [u8; 88],
    notes_requested: [Option<u8>; 88],
    notes_sent: [Option<u8>; 88],
    pedals_requested: [bool; 3],
    pedals_sent: [bool; 3],
}

impl Connection {
    fn open(
        selector: &PortSelector,
        generation: u64,
        events: &mut StatusReporter,
    ) -> Result<Option<Self>, String> {
        let MidiPorts {
            mut midi_in,
            midi_out,
            input_port,
            output_port,
            input_name,
            output_name,
            input_id,
            output_id,
        } = match ports::select(selector)? {
            Some(ports) => ports,
            None => return Ok(None),
        };
        let probe_in = MidiInput::new("piano-self-midi-probe-in")
            .map_err(|e| format!("MIDI input probe: {e:?}"))?;
        let probe_out = MidiOutput::new("piano-self-midi-probe-out")
            .map_err(|e| format!("MIDI output probe: {e:?}"))?;

        let (packets, receiver) = mpsc::sync_channel(CALLBACK_PACKETS);
        let input_control = Arc::new(InputControl {
            active: AtomicBool::new(true),
            failed: AtomicBool::new(false),
            overflow: AtomicBool::new(false),
            handshake_allowed: AtomicBool::new(false),
        });
        midi_in.ignore(Ignore::None);
        let input_connection = midi_in
            .connect(
                &input_port,
                "piano-self-midi-input",
                receive_input,
                InputCallback {
                    packets,
                    control: Arc::clone(&input_control),
                },
            )
            .map_err(|e| format!("MIDI input connection: {e:?}"))?;

        // 先注册接收回调, 再打开发送端和发送厂商请求.
        let output_connection = match midi_out.connect(&output_port, "piano-self-midi-output") {
            Ok(connection) => connection,
            Err(e) => {
                input_control.active.store(false, Ordering::Release);
                input_connection.close();
                return Err(format!("MIDI output connection: {e:?}"));
            }
        };

        let now = Instant::now();
        let mut connection = Self {
            generation,
            selector: selector.clone(),
            probe_in,
            probe_out,
            input_connection: Some(input_connection),
            output_connection: Some(output_connection),
            input_name,
            output_name,
            input_id,
            output_id,
            packets: receiver,
            input_control,
            parser: MidiParser::default(),
            handshake: Handshake::new(now),
            control_queue: VecDeque::new(),
            app_queue: VecDeque::new(),
            next_send: now,
            next_port_check: now + PORT_CHECK_INTERVAL,
            calibration_queried: false,
            lights_ready: false,
            desired_lights: [0; 88],
            sent_lights: [0; 88],
            notes_requested: [None; 88],
            notes_sent: [None; 88],
            pedals_requested: [false; 3],
            pedals_sent: [false; 3],
        };

        if !events.update(true, false) {
            connection.close(events);
            return Err("event receiver closed".to_owned());
        }
        Ok(Some(connection))
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Note { note, down, velocity } => {
                if !(21..=108).contains(&note) {
                    return;
                }
                let index = (note - 21) as usize;
                if down {
                    if !(1..=127).contains(&velocity) {
                        return;
                    }
                    self.notes_requested[index] = Some(velocity);
                    self.app_queue
                        .push_back(OutgoingMessage::note(note, true, velocity));
                } else if self.notes_requested[index].is_some() || self.notes_sent[index].is_some() {
                    self.notes_requested[index] = None;
                    self.app_queue.push_back(OutgoingMessage::note(note, false, 0));
                }
                self.reconcile_overloaded();
            }
            Command::Pedal { controller, down } => {
                let Some(index) = pedal_index(controller) else {
                    return;
                };
                if down {
                    self.pedals_requested[index] = true;
                    self.app_queue.push_back(OutgoingMessage::pedal(controller, true));
                } else if self.pedals_requested[index] || self.pedals_sent[index] {
                    self.pedals_requested[index] = false;
                    self.app_queue
                        .push_back(OutgoingMessage::pedal(controller, false));
                }
                self.reconcile_overloaded();
            }
            Command::Light { note, color } => {
                if self.lights_ready && (21..=108).contains(&note) && color <= 2 {
                    self.desired_lights[(note - 21) as usize] = color;
                }
            }
            Command::Shutdown(acknowledge) => {
                let _ = acknowledge.send(());
            }
        }
    }

    fn reconcile_overloaded(&mut self) {
        if self.app_queue.len() <= MAX_PENDING_ACTIONS {
            return;
        }

        // 只留各目标最后一次必要变化, 跨目标保持原顺序.
        let mut last_note = [None; 88];
        let mut last_pedal = [None; 3];
        for (position, message) in self.app_queue.iter().enumerate() {
            match message.target {
                OutputTarget::Note(note) => last_note[(note - 21) as usize] = Some(position),
                OutputTarget::Pedal(controller) => {
                    if let Some(index) = pedal_index(controller) {
                        last_pedal[index] = Some(position);
                    }
                }
                OutputTarget::Other => {}
            }
        }

        let previous = std::mem::take(&mut self.app_queue);
        for (position, message) in previous.into_iter().enumerate() {
            let desired = match message.target {
                OutputTarget::Note(note) => {
                    let index = (note - 21) as usize;
                    if last_note[index] != Some(position)
                        || self.notes_requested[index].is_some()
                            == self.notes_sent[index].is_some()
                    {
                        None
                    } else {
                        Some(match self.notes_requested[index] {
                            Some(velocity) => OutgoingMessage::note(note, true, velocity),
                            None => OutgoingMessage::note(note, false, 0),
                        })
                    }
                }
                OutputTarget::Pedal(controller) => {
                    let Some(index) = pedal_index(controller) else {
                        continue;
                    };
                    if last_pedal[index] != Some(position)
                        || self.pedals_requested[index] == self.pedals_sent[index]
                    {
                        None
                    } else {
                        Some(OutgoingMessage::pedal(
                            controller,
                            self.pedals_requested[index],
                        ))
                    }
                }
                OutputTarget::Other => None,
            };
            if let Some(message) = desired {
                self.app_queue.push_back(message);
            }
        }
    }

    fn poll_duration(&self, now: Instant) -> Duration {
        if now >= self.next_send {
            POLL_INTERVAL
        } else {
            self.next_send.saturating_duration_since(now).min(POLL_INTERVAL)
        }
    }

    fn tick(&mut self, events: &mut StatusReporter, allow_play: bool) -> bool {
        let now = Instant::now();
        // 丢帧可能丢失松键, 必须重建会话而不能继续沿用物理按下状态.
        if self.input_control.failed.load(Ordering::Acquire)
            || self.input_control.overflow.load(Ordering::Acquire)
        {
            return false;
        }
        if now >= self.next_port_check {
            if !self.ports_alive() {
                return false;
            }
            self.next_port_check = now + PORT_CHECK_INTERVAL;
        }
        if !self.receive(events) {
            return false;
        }
        if !self.step_handshake(now) {
            return false;
        }
        self.flush_output(events, allow_play)
    }

    fn ports_alive(&self) -> bool {
        let input_alive = self
            .probe_in
            .find_port_by_id(self.input_id.clone())
            .and_then(|port| self.probe_in.port_name(&port).ok())
            .map(|name| name == self.input_name)
            .unwrap_or(false);
        let output_alive = self
            .probe_out
            .find_port_by_id(self.output_id.clone())
            .and_then(|port| self.probe_out.port_name(&port).ok())
            .map(|name| name == self.output_name)
            .unwrap_or(false);
        input_alive && output_alive
    }

    fn receive(&mut self, events: &mut StatusReporter) -> bool {
        for _ in 0..CALLBACK_PACKETS {
            let packet = match self.packets.try_recv() {
                Ok(packet) => packet,
                Err(_) => break,
            };
            let now = Instant::now();
            for &byte in &packet.bytes[..packet.len] {
                let Some(message) = self.parser.push(byte) else {
                    continue;
                };
                if !self.handle_message(message, packet.handshake_allowed, now, events) {
                    return false;
                }
            }
        }
        true
    }

    fn handle_message(
        &mut self,
        message: MidiMessage,
        handshake_allowed: bool,
        now: Instant,
        events: &mut StatusReporter,
    ) -> bool {
        match message {
            MidiMessage::Data(bytes) => {
                let status = bytes[0];
                let channel = status & 0x0F;
                let data1 = bytes[1];
                let data2 = bytes[2];
                let event = match status & 0xF0 {
                    0x90 if (21..=108).contains(&data1) => Some(Event::Note {
                        channel,
                        note: data1,
                        velocity: data2,
                        down: data2 != 0,
                    }),
                    0x80 if (21..=108).contains(&data1) => Some(Event::Note {
                        channel,
                        note: data1,
                        velocity: data2,
                        down: false,
                    }),
                    0xB0 if PEDALS.contains(&data1) => Some(Event::Pedal {
                        channel,
                        controller: data1,
                        value: data2,
                    }),
                    _ => None,
                };
                event.map(|event| events.send(event)).unwrap_or(true)
            }
            MidiMessage::SysEx(frame) => {
                if handshake_allowed {
                    self.handle_sysex(&frame, now);
                }
                true
            }
            MidiMessage::Realtime(_) => true,
        }
    }

    fn handle_sysex(&mut self, frame: &[u8], now: Instant) {
        if !self.input_control.handshake_allowed.load(Ordering::Acquire) {
            return;
        }
        // 校准可晚到, 本轮有效性由端口连接和已发查询约束.
        if self.calibration_queried && protocol::calibration_state(frame).is_some() {
            return;
        }

        match self.handshake {
            Handshake::Connect { .. } if protocol::connect_response(frame) => {
                self.handshake = Handshake::Calibration {
                    query_at: now + Duration::from_millis(100),
                };
                self.control_queue.push_back(OutgoingMessage::control(
                    CALIBRATION_QUERY,
                    10,
                    SentAction::CalibrationQuery,
                ));
            }
            Handshake::Static { .. } => {
                let Some(name) = protocol::static_device_name(frame) else {
                    return;
                };
                if !self.selector.matches(&name) && !self.selector.matches(&self.input_name) {
                    return;
                }
                self.handshake = Handshake::EnablingLights;
                self.control_queue.push_back(OutgoingMessage::control(
                    ALL_LIGHTS_OFF,
                    10,
                    SentAction::ReadyLights(self.generation),
                ));
            }
            _ => {}
        }
    }

    fn step_handshake(&mut self, now: Instant) -> bool {
        match self.handshake {
            Handshake::Connect { attempts, retry_at } if now >= retry_at => {
                if attempts >= 5 {
                    self.degrade();
                    return true;
                }
                self.control_queue.push_back(OutgoingMessage::control(
                    CONNECT,
                    10,
                    SentAction::ConnectRequest,
                ));
                self.handshake = Handshake::Connect {
                    attempts: attempts + 1,
                    retry_at: now + RECONNECT_INTERVAL,
                };
            }
            Handshake::Calibration { query_at } if now >= query_at => {
                self.handshake = Handshake::Static {
                    attempts: 1,
                    deadline: now + STATIC_TIMEOUT,
                };
                self.control_queue
                    .push_back(OutgoingMessage::control(STATIC_QUERY, 100, SentAction::None));
            }
            Handshake::Static { attempts, deadline } if now >= deadline => {
                if attempts >= 2 {
                    self.degrade();
                } else {
                    self.handshake = Handshake::Static {
                        attempts: attempts + 1,
                        deadline: now + STATIC_TIMEOUT,
                    };
                    self.control_queue.push_back(OutgoingMessage::control(
                        STATIC_QUERY,
                        100,
                        SentAction::None,
                    ));
                }
            }
            _ => {}
        }
        true
    }

    fn degrade(&mut self) {
        self.handshake = Handshake::Degraded;
        self.control_queue.clear();
    }

    fn flush_output(&mut self, events: &mut StatusReporter, allow_play: bool) -> bool {
        let now = Instant::now();
        if now < self.next_send {
            return true;
        }

        let message = if let Some(message) = self.control_queue.pop_front() {
            Some(message)
        } else if allow_play {
            self.app_queue
                .pop_front()
                .or_else(|| self.next_light_message())
        } else {
            None
        };
        let Some(message) = message else {
            return true;
        };

        if matches!(message.action, SentAction::ConnectRequest) {
            self.input_control
                .handshake_allowed
                .store(true, Ordering::Release);
        }
        if self.send_output(message.data()).is_err() {
            return false;
        }
        self.next_send = Instant::now() + message.wait;
        match message.action {
            SentAction::None | SentAction::ConnectRequest => {}
            SentAction::CalibrationQuery => self.calibration_queried = true,
            SentAction::ReadyLights(generation) => {
                if self.generation == generation && matches!(self.handshake, Handshake::EnablingLights) {
                    self.handshake = Handshake::Ready;
                    self.lights_ready = true;
                    if !events.update(true, true) {
                        return false;
                    }
                }
            }
            SentAction::Light { index, color } => {
                self.sent_lights[index as usize] = color;
            }
        }

        match message.target {
            OutputTarget::Note(note) => {
                self.notes_sent[(note - 21) as usize] = if message.release {
                    None
                } else {
                    Some(message.data()[2])
                };
            }
            OutputTarget::Pedal(controller) => {
                if let Some(index) = pedal_index(controller) {
                    self.pedals_sent[index] = !message.release;
                }
            }
            OutputTarget::Other => {}
        }
        true
    }

    fn next_light_message(&self) -> Option<OutgoingMessage> {
        if !self.lights_ready {
            return None;
        }
        let index = (0..88).find(|&i| self.desired_lights[i] != self.sent_lights[i])?;
        Some(OutgoingMessage::light(index as u8, self.desired_lights[index]))
    }

    fn send_output(&mut self, bytes: &[u8]) -> Result<(), String> {
        let output = self
            .output_connection
            .as_mut()
            .ok_or_else(|| "MIDI output is closed".to_owned())?;
        output.send(bytes).map_err(|e| format!("MIDI send: {e:?}"))
    }

    fn close(&mut self, events: &mut StatusReporter) {
        self.input_control.active.store(false, Ordering::Release);
        self.input_control
            .handshake_allowed
            .store(false, Ordering::Release);
        self.control_queue.clear();
        self.app_queue.clear();
        self.lights_ready = false;
        self.desired_lights = [0; 88];
        self.sent_lights = [0; 88];
        self.handshake = Handshake::Degraded;

        self.cleanup_output();
        if let Some(input) = self.input_connection.take() {
            input.close();
        }
        if let Some(output) = self.output_connection.take() {
            output.close();
        }
        events.update(false, false);
    }

    fn cleanup_output(&mut self) {
        let mut healthy = true;
        for index in 0..88 {
            if self.notes_sent[index].is_some() && healthy {
                healthy = self.cleanup_send(&[0x80, index as u8 + 21, 0], 5);
                if healthy {
                    self.notes_sent[index] = None;
                }
            }
        }
        for (index, controller) in PEDALS.iter().copied().enumerate() {
            if self.pedals_sent[index] && healthy {
                healthy = self.cleanup_send(&[0xB0, controller, 0], 5);
                if healthy {
                    self.pedals_sent[index] = false;
                }
            }
        }
        if healthy {
            healthy = self.cleanup_send(ALL_LIGHTS_OFF, 10);
        }
        if healthy {
            self.cleanup_send(DISCONNECT, 10);
        }

        // midir::send 同步等待后端写入, 关闭前给系统队列留出排空时间.
        thread::sleep(Duration::from_millis(50));
    }

    fn cleanup_send(&mut self, bytes: &[u8], wait_ms: u64) -> bool {
        if self.send_output(bytes).is_err() {
            return false;
        }
        thread::sleep(Duration::from_millis(wait_ms));
        true
    }
}

fn pedal_index(controller: u8) -> Option<usize> {
    PEDALS.iter().position(|&pedal| pedal == controller)
}

fn report_error(last_error: &mut String, message: String) {
    if *last_error != message {
        eprintln!("MIDI: {message}");
        *last_error = message;
    }
}

enum CommandBatch {
    Ready { backlog: bool },
    Shutdown(Sender<()>),
    Disconnected,
}

fn drain_commands(
    commands: &Receiver<Command>,
    mut connection: Option<&mut Connection>,
    first: Option<Command>,
) -> CommandBatch {
    let mut pending = first;
    let mut count = 0;
    loop {
        if let Some(command) = pending.take() {
            match command {
                Command::Shutdown(acknowledge) => return CommandBatch::Shutdown(acknowledge),
                command => {
                    if let Some(open) = connection.as_mut() {
                        open.command(command);
                    }
                }
            }
            count += 1;
        }
        if count >= MAX_COMMAND_BATCH {
            return CommandBatch::Ready { backlog: true };
        }
        match commands.try_recv() {
            Ok(command) => pending = Some(command),
            Err(mpsc::TryRecvError::Empty) => return CommandBatch::Ready { backlog: false },
            Err(mpsc::TryRecvError::Disconnected) => return CommandBatch::Disconnected,
        }
    }
}

fn worker(
    events: tokio::sync::mpsc::UnboundedSender<Event>,
    commands: Receiver<Command>,
) {
    let mut status = StatusReporter::new(events);
    if !status.send(Event::Status {
        connected: false,
        lights: false,
    }) {
        return;
    }

    let selector = PortSelector::from_env();
    let mut connection: Option<Connection> = None;
    let mut next_attempt = Instant::now();
    let mut last_error = String::new();
    let mut generation = 0u64;
    let mut first_attempt = true;
    let mut command_backlog = false;

    loop {
        if status.closed() {
            if let Some(mut open) = connection.take() {
                open.close(&mut status);
            }
            return;
        }
        if connection.is_none() {
            let first = if !command_backlog && first_attempt {
                first_attempt = false;
                match commands.try_recv() {
                    Ok(command) => Some(command),
                    Err(mpsc::TryRecvError::Empty) => None,
                    Err(mpsc::TryRecvError::Disconnected) => return,
                }
            } else if !command_backlog {
                match commands.recv_timeout(RECONNECT_INTERVAL) {
                    Ok(command) => Some(command),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            } else {
                None
            };
            command_backlog = match drain_commands(&commands, None, first) {
                CommandBatch::Ready { backlog } => backlog,
                CommandBatch::Shutdown(acknowledge) => {
                    let _ = acknowledge.send(());
                    return;
                }
                CommandBatch::Disconnected => return,
            };
            if command_backlog || Instant::now() < next_attempt {
                continue;
            }

            let result = match &selector {
                Ok(selector) => Connection::open(selector, generation, &mut status),
                Err(error) => Err(error.clone()),
            };
            generation = generation.wrapping_add(1);
            match result {
                Ok(Some(opened)) => {
                    connection = Some(opened);
                    last_error.clear();
                }
                Ok(None) => last_error.clear(),
                Err(error) => report_error(&mut last_error, error),
            }
            next_attempt = Instant::now() + RECONNECT_INTERVAL;
            continue;
        }

        let wait = connection.as_ref().unwrap().poll_duration(Instant::now());
        let first = if command_backlog {
            None
        } else {
            match commands.recv_timeout(wait) {
                Ok(command) => Some(command),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    if let Some(mut open) = connection.take() {
                        open.close(&mut status);
                    }
                    return;
                }
            }
        };
        command_backlog = match drain_commands(&commands, connection.as_mut(), first) {
            CommandBatch::Ready { backlog } => backlog,
            CommandBatch::Shutdown(acknowledge) => {
                if let Some(mut open) = connection.take() {
                    open.close(&mut status);
                }
                let _ = acknowledge.send(());
                return;
            }
            CommandBatch::Disconnected => {
                if let Some(mut open) = connection.take() {
                    open.close(&mut status);
                }
                return;
            }
        };
        // 积压命令未排空时不播放, 防止 Shutdown 被剩余演奏动作拖延.
        if !connection
            .as_mut()
            .unwrap()
            .tick(&mut status, !command_backlog)
        {
            if let Some(mut open) = connection.take() {
                open.close(&mut status);
            }
            next_attempt = Instant::now() + RECONNECT_INTERVAL;
        }
    }
}
