//! Opt-in integration with the upstream LdacA2dp backend on Windows.

#![forbid(unsafe_code)]

use serde::Deserialize;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};
use win_sys::bt_paired::{PairedDevice, format_address, paired_devices};
use win_sys::service::program_data_dir;

/// First argument accepted by bluecaster-core for its native A2DP mode.
pub const NATIVE_ARG: &str = "--native-a2dp";

const USAGE: &str = "Usage: bluecaster-native status | run [--hq] | export-config <new-file>\n\
                     Also available as bluecaster-core --native-a2dp <command>.\n\
                     Run requires the XM5 driver and companion engine. No driver is installed.\n\
                     Choose a private path for the export: it contains the headset Bluetooth address.";
const MAX_STATUS_AGE: Duration = Duration::from_secs(5);
const MAX_STATUS_BYTES: u64 = 4096;

enum Action<'a> {
    Status,
    Export(&'a Path),
    Run { high: bool },
}

/// Runs without initializing BlueCaster's resident process or WinUSB workflow.
pub fn run(args: &[String]) -> i32 {
    let action = match args {
        [] => {
            println!("{USAGE}");
            return 0;
        }
        [arg] if matches!(arg.as_str(), "--help" | "-h") => {
            println!("{USAGE}");
            return 0;
        }
        [arg] if arg == "status" => Action::Status,
        [arg] if arg == "run" => Action::Run { high: false },
        [arg, flag] if arg == "run" && flag == "--hq" => Action::Run { high: true },
        [arg, file] if arg == "export-config" && !file.is_empty() && !file.starts_with('-') => {
            Action::Export(Path::new(file))
        }
        _ => {
            eprintln!("{USAGE}");
            return 2;
        }
    };

    match run_command(action) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{error}");
            1
        }
    }
}

fn run_command(action: Action<'_>) -> Result<(), String> {
    let devices = paired_devices().map_err(|_| "Could not read the paired Bluetooth devices from Windows.")?;
    let (address, connected) = select(&devices).map_err(|error| match error {
        SelectionError::Missing => "No authenticated classic Bluetooth WH-1000XM5 pairing was found in Windows.",
        SelectionError::Ambiguous => "Multiple paired WH-1000XM5 headsets were found in Windows.",
    })?;
    if let Action::Export(path) = action {
        let program_data = program_data_dir().map_err(|_| "Could not locate the Windows ProgramData folder.")?;
        write_config(path, &program_data, &address)
            .map_err(|error| format!("Could not export the configuration. {error}"))?;
        println!("Configuration exported. The file contains the WH-1000XM5 Bluetooth address. Keep it private.");
        return Ok(());
    }

    if !connected {
        return Err("WH-1000XM5 is paired and disconnected in Windows.".into());
    }
    let folder = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or("Could not locate LocalAppData.")?
        .join("BlueCaster")
        .join("native-a2dp");
    if let Action::Run { high } = action {
        return start_engine(&folder, &address, high).map_err(|e| e.to_string());
    }
    let filename = format!("{}.json", format_address(&address).replace(':', "-"));
    // The session process opens this file with exclusive sharing. This is
    // a liveness hint only. Local status files are not authenticated.
    if !matches!(File::open(folder.join("session.lock")), Err(e) if e.raw_os_error() == Some(32)) {
        return Err("WH-1000XM5: no foreground native session detected.".into());
    }
    let path = folder.join("LdacA2dp").join("status").join(filename);
    match read_status(&path) {
        Status::Streaming(codec, bitrate) => {
            let codec = match codec {
                Codec::Ldac => "LDAC",
                Codec::Sbc => "SBC",
            };
            println!("WH-1000XM5: LdacA2dp reports an active {codec} stream at {bitrate} kbps nominal.");
            Ok(())
        }
        Status::Standby => Err("WH-1000XM5: LdacA2dp reports the A2DP stream is in standby.".into()),
        Status::Missing => Err("WH-1000XM5: no LdacA2dp status snapshot is available.".into()),
        Status::Stale => Err("WH-1000XM5: the LdacA2dp status snapshot is older than 5 seconds.".into()),
        Status::Invalid => Err("WH-1000XM5: the LdacA2dp status snapshot is invalid or unreadable.".into()),
        Status::Unverified => Err("WH-1000XM5: the LdacA2dp status snapshot lacks real driver metadata.".into()),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum SelectionError {
    Missing,
    Ambiguous,
}

fn select(devices: &[PairedDevice]) -> Result<([u8; 6], bool), SelectionError> {
    let mut matching = devices.iter().filter(|device| {
        device.authenticated
            && device.is_a2dp_sink()
            && device.address != [0; 6]
            && (device.name.eq_ignore_ascii_case("WH-1000XM5") || device.name.eq_ignore_ascii_case("Sony WH-1000XM5"))
    });
    let first = matching.next().ok_or(SelectionError::Missing)?;
    let mut connected = first.connected;
    for device in matching {
        if device.address != first.address {
            return Err(SelectionError::Ambiguous);
        }
        connected |= device.connected;
    }
    Ok((first.address, connected))
}

#[derive(Debug, PartialEq, Eq)]
enum Status {
    Missing,
    Stale,
    Invalid,
    Unverified,
    Standby,
    Streaming(Codec, u16),
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
enum Codec {
    #[serde(rename = "LDAC")]
    Ldac,
    #[serde(rename = "SBC")]
    Sbc,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Avrcp {
    None,
    Closed,
    Opening,
    Connected,
    AbsoluteVolume,
    NoAbsoluteVolume,
    Unknown,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    codec: Codec,
    sample_rate: u32,
    bit_depth: u8,
    bitrate_kbps: u16,
    streaming: bool,
    avrcp: Avrcp,
}

fn classify(bytes: &[u8], modified: SystemTime, now: SystemTime) -> Status {
    match now.duration_since(modified) {
        Ok(age) if age > MAX_STATUS_AGE => return Status::Stale,
        Err(_) => return Status::Invalid,
        _ => {}
    }
    let Ok(snapshot) = serde_json::from_slice::<Snapshot>(bytes) else {
        return Status::Invalid;
    };
    let valid_format = match snapshot.codec {
        Codec::Ldac => {
            matches!(snapshot.sample_rate, 44100 | 48000 | 88200 | 96000) && matches!(snapshot.bit_depth, 16 | 24)
        }
        Codec::Sbc => matches!(snapshot.sample_rate, 16000 | 32000 | 44100 | 48000) && snapshot.bit_depth == 16,
    };
    if !valid_format || !(1..=990).contains(&snapshot.bitrate_kbps) {
        return Status::Invalid;
    }
    // Upstream's null sink can use the real address for a simulation. Only
    // DriverSink::Info supplies a known AVRCP state, including `none` for a
    // real session without an AVRCP controller.
    if matches!(snapshot.avrcp, Avrcp::Unknown) {
        return Status::Unverified;
    }
    if snapshot.streaming { Status::Streaming(snapshot.codec, snapshot.bitrate_kbps) } else { Status::Standby }
}

fn read_status(path: &Path) -> Status {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Status::Missing,
        Err(_) => return Status::Invalid,
    };
    let Ok(metadata) = file.metadata() else {
        return Status::Invalid;
    };
    let Ok(modified) = metadata.modified() else {
        return Status::Invalid;
    };
    if !metadata.is_file() || metadata.len() > MAX_STATUS_BYTES {
        return Status::Invalid;
    }
    // Read metadata and contents from the same open file: the backend replaces
    // the pathname atomically when publishing the next snapshot.
    let mut bytes = Vec::new();
    match file.take(MAX_STATUS_BYTES + 1).read_to_end(&mut bytes) {
        Ok(count) if count as u64 <= MAX_STATUS_BYTES => classify(&bytes, modified, SystemTime::now()),
        _ => Status::Invalid,
    }
}

fn session_request(address: &[u8; 6], high: bool) -> io::Result<String> {
    if *address == [0; 6] {
        return Err(io::Error::other("Refusing an unspecified headset."));
    }
    Ok(format!("{}\n{}\n", format_address(address), profile(address, high)))
}

fn start_engine(folder: &Path, address: &[u8; 6], high: bool) -> io::Result<()> {
    if win_sys::elevation::is_elevated() {
        return Err(io::Error::other("Use a non-elevated terminal for the foreground engine."));
    }
    let request = session_request(address, high)?;
    let engine = std::env::current_exe()?.with_file_name("bluecaster-xm5-engine.exe");
    if !engine.is_file() {
        return Err(io::Error::other("Missing bluecaster-xm5-engine.exe next to this executable."));
    }
    std::fs::create_dir_all(folder)?;
    let mut child =
        Command::new(engine).current_dir(folder).arg("--device").stdin(Stdio::piped()).stdout(Stdio::null()).spawn()?;
    let sent = child.stdin.take().expect("piped stdin").write_all(request.as_bytes());
    let status = child.wait()?;
    sent?;
    if !status.success() {
        return Err(io::Error::other("Session unavailable. Check the XM5 profile driver and connection."));
    }
    Ok(())
}

fn write_config(path: &Path, program_data: &Path, address: &[u8; 6]) -> io::Result<()> {
    let filename = path
        .file_name()
        .filter(|name| !name.to_string_lossy().contains(':'))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Choose a new file path."))?;
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let parent = parent.canonicalize()?;
    let program_data = program_data.canonicalize()?;
    // Canonicalize first to resolve any junction in the user-supplied path.
    let normalized_parent = parent.to_string_lossy().to_lowercase();
    let normalized_program_data = program_data.to_string_lossy().to_lowercase();
    if Path::new(&normalized_parent).starts_with(Path::new(&normalized_program_data)) {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "Choose a path outside ProgramData."));
    }
    let mut bytes = serde_json::to_vec_pretty(&profile(address, false))?;
    bytes.push(b'\n');
    let mut output = OpenOptions::new().write(true).create_new(true).open(parent.join(filename))?;
    output.write_all(&bytes)
}

fn profile(address: &[u8; 6], high: bool) -> serde_json::Value {
    serde_json::json!({ "devices": { (format_address(address)): {
        "driver": "Ldac",
        "codec": "LDAC",
        "allowMono": false,
        "allowStereo": true,
        "rate44": false,
        "rate48": true,
        "rate88": false,
        "rate96": false,
        "bits16": false,
        "bits24": true,
        "channelMode": "Stereo",
        "quality": if high { "HQ" } else { "SQ" },
        "adaptive": true,
        "holdSeconds": 3,
    }}})
}

#[cfg(test)]
mod tests;
