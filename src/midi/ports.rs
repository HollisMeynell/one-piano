use midir::{MidiInput, MidiInputPort, MidiOutput, MidiOutputPort};
use std::env::{self, VarError};

#[derive(Clone)]
pub struct PortSelector {
    needle: String,
}

impl PortSelector {
    pub fn from_env() -> Result<Self, String> {
        match env::var("PIANO_PORT") {
            Ok(name) if name.trim().is_empty() => Ok(Self {
                needle: "the one".to_owned(),
            }),
            Ok(name) => Ok(Self {
                needle: name.trim().to_ascii_lowercase(),
            }),
            Err(VarError::NotPresent) => Ok(Self {
                needle: "the one".to_owned(),
            }),
            Err(VarError::NotUnicode(_)) => Err("PIANO_PORT must be valid UTF-8".to_owned()),
        }
    }

    pub fn matches(&self, name: &str) -> bool {
        name.to_ascii_lowercase().contains(&self.needle)
    }
}

#[cfg(target_os = "linux")]
pub(super) fn open_raw(selector: &PortSelector) -> std::io::Result<Option<super::Port>> {
    use std::fs::{self, OpenOptions};
    use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};

    if !selector.matches("The ONE Piano") {
        return Ok(None);
    }
    let mut found = None;
    for entry in fs::read_dir("/sys/class/sound")? {
        let entry = entry?;
        let name = entry.file_name();
        let node = name.to_string_lossy();
        if !node.starts_with("midiC") || !node.ends_with("D0") {
            continue;
        }
        let path = entry.path().canonicalize()?;
        let Some(usb) = path.ancestors().find(|p| p.join("idVendor").exists()) else {
            continue;
        };
        if fs::read_to_string(usb.join("idVendor"))?.trim() != "0a67"
            || fs::read_to_string(usb.join("idProduct"))?.trim() != "3f13"
        {
            continue;
        }
        if found.is_some() {
            return Err(std::io::Error::other("multiple The ONE MIDI devices"));
        }
        let file = OpenOptions::new().read(true).write(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
            .open(std::path::Path::new("/dev/snd").join(&name))?;
        let meta = file.metadata()?;
        let dev = format!("116:{}", libc::minor(meta.rdev()));
        if !meta.file_type().is_char_device() || libc::major(meta.rdev()) != 116
            || fs::read_to_string(path.join("dev"))?.trim() != dev
        {
            return Err(std::io::Error::other("unexpected MIDI device node"));
        }
        found = Some(super::Port::Raw(file));
    }
    Ok(found)
}

pub struct MidiPorts {
    pub midi_in: MidiInput,
    pub midi_out: MidiOutput,
    pub input_port: MidiInputPort,
    pub output_port: MidiOutputPort,
    pub input_name: String,
    pub output_name: String,
    pub input_id: String,
    pub output_id: String,
}

struct NamedPort<P> {
    port: P,
    name: String,
    id: String,
    device: String,
}

pub fn select(selector: &PortSelector) -> Result<Option<MidiPorts>, String> {
    let midi_in = MidiInput::new("piano-self-midi-in").map_err(|e| format!("MIDI input: {e:?}"))?;
    let midi_out =
        MidiOutput::new("piano-self-midi-out").map_err(|e| format!("MIDI output: {e:?}"))?;
    let inputs = input_candidates(&midi_in, selector);
    let outputs = output_candidates(&midi_out, selector);

    if inputs.is_empty() || outputs.is_empty() {
        return Ok(None);
    }

    let mut pairs = Vec::new();
    for (input_index, input) in inputs.iter().enumerate() {
        for (output_index, output) in outputs.iter().enumerate() {
            let same_id = !input.id.is_empty()
                && input.id != "0"
                && input.id == output.id;

            // ALSA 的双向端口共用地址, 不同地址可能属于其他客户端.
            if cfg!(target_os = "linux") && !same_id {
                continue;
            }

            let input_usb = input.id.to_ascii_lowercase().contains("usb#");
            let output_usb = output.id.to_ascii_lowercase().contains("usb#");
            if input_usb && output_usb && !same_id {
                continue;
            }

            if same_id || (!input.device.is_empty() && input.device == output.device) {
                pairs.push((input_index, output_index, same_id));
            }
        }
    }

    let strong: Vec<_> = pairs.iter().copied().filter(|pair| pair.2).collect();
    let candidates = if strong.is_empty() { pairs } else { strong };
    if candidates.is_empty() {
        return Ok(None);
    }
    if candidates.len() != 1 {
        return Err("MIDI port pairing is ambiguous; use a more specific PIANO_PORT".to_owned());
    }

    let (input_index, output_index, _) = candidates[0];
    let input = &inputs[input_index];
    let output = &outputs[output_index];
    Ok(Some(MidiPorts {
        midi_in,
        midi_out,
        input_port: input.port.clone(),
        output_port: output.port.clone(),
        input_name: input.name.clone(),
        output_name: output.name.clone(),
        input_id: input.id.clone(),
        output_id: output.id.clone(),
    }))
}

fn input_candidates(input: &MidiInput, selector: &PortSelector) -> Vec<NamedPort<MidiInputPort>> {
    input
        .ports()
        .into_iter()
        .filter_map(|port| {
            let name = input.port_name(&port).ok()?;
            let id = port.id();
            if !selector.matches(&name) {
                return None;
            }
            Some(NamedPort {
                device: device_name(&name),
                port,
                name,
                id,
            })
        })
        .collect()
}

fn output_candidates(
    output: &MidiOutput,
    selector: &PortSelector,
) -> Vec<NamedPort<MidiOutputPort>> {
    output
        .ports()
        .into_iter()
        .filter_map(|port| {
            let name = output.port_name(&port).ok()?;
            let id = port.id();
            if !selector.matches(&name) {
                return None;
            }
            Some(NamedPort {
                device: device_name(&name),
                port,
                name,
                id,
            })
        })
        .collect()
}

fn device_name(name: &str) -> String {
    let mut name = name.trim().to_ascii_lowercase();
    for suffix in [
        " midi input",
        " midi output",
        " input",
        " output",
        " midi in",
        " midi out",
        " (in)",
        " (out)",
        " in",
        " out",
    ] {
        if let Some(base) = name.strip_suffix(suffix) {
            name = base.trim().to_owned();
            break;
        }
    }
    name
}
