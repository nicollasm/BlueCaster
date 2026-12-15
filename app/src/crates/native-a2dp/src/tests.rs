use super::*;

#[test]
fn sends_a_private_single_device_profile_to_the_foreground_engine() {
    let address = [2, 0, 0, 0, 0, 1];
    for high in [true, false] {
        let payload = session_request(&address, high).unwrap();
        let mut lines = payload.lines();
        assert_eq!(lines.next(), Some("02:00:00:00:00:01"));
        let json: serde_json::Value = serde_json::from_str(lines.next().unwrap()).unwrap();
        assert!(lines.next().is_none());
        let devices = json["devices"].as_object().unwrap();
        assert_eq!(devices.len(), 1);
        let device = &devices["02:00:00:00:00:01"];
        assert_eq!(device["codec"], "LDAC");
        assert_eq!(device["quality"], if high { "HQ" } else { "SQ" });
        assert_eq!(device["adaptive"], true);
        assert_eq!(device["rate48"], true);
        assert_eq!(device["rate96"], false);
    }
    assert!(session_request(&[0; 6], false).is_err());
    assert_eq!(run(&["run".into(), "unexpected".into()]), 2);
}

const LDAC: &[u8] = br#"{"codec":"LDAC","channelMode":"Stereo","sampleRate":96000,"bitDepth":24,"bitrateKbps":660,"streaming":true,"quality":"SQ","droppedPackets":0,"avrcp":"none","absoluteVolume":false,"volumeDb":0.0,"muted":false}"#;

fn modified() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(60)
}

fn snapshot(old_ms: u64, bytes: &[u8]) -> Status {
    classify(bytes, modified(), modified() + Duration::from_millis(old_ms))
}

fn replace(text: &[u8], from: &str, to: &str) -> Vec<u8> {
    std::str::from_utf8(text).unwrap().replace(from, to).into_bytes()
}

#[test]
fn accepts_recent_active_ldac_or_sbc() {
    assert_eq!(snapshot(5000, LDAC), Status::Streaming(Codec::Ldac, 660));
    assert_eq!(snapshot(0, LDAC), Status::Streaming(Codec::Ldac, 660));
    let sbc = replace(LDAC, r#""LDAC""#, r#""SBC""#);
    let sbc = replace(&sbc, "96000", "48000");
    let sbc = replace(&sbc, r#""bitDepth":24"#, r#""bitDepth":16"#);
    let sbc = replace(&sbc, r#""SQ""#, r#""bp53""#);
    let sbc = replace(&sbc, "660", "357");
    assert_eq!(snapshot(50, &sbc), Status::Streaming(Codec::Sbc, 357));
}

#[test]
fn hides_bitrate_when_snapshot_is_stale_standby_or_simulated() {
    assert_eq!(snapshot(5001, LDAC), Status::Stale);
    assert_eq!(classify(LDAC, modified(), SystemTime::UNIX_EPOCH), Status::Invalid);
    let standby = replace(LDAC, r#""streaming":true"#, r#""streaming":false"#);
    assert_eq!(snapshot(200, &standby), Status::Standby);
    let simulated = replace(LDAC, r#""avrcp":"none""#, r#""avrcp":"unknown""#);
    assert_eq!(snapshot(200, &simulated), Status::Unverified);
}

#[test]
fn rejects_incomplete_or_invalid_status() {
    for bytes in [b"{}".as_slice(), b"not JSON", b"{\"codec\":\"LDAC\",\"streaming\":true,\"bitrateKbps\":990}"] {
        assert_eq!(snapshot(200, bytes), Status::Invalid);
    }
    for bytes in [
        replace(LDAC, "660", "0"),
        replace(LDAC, "660", "991"),
        replace(LDAC, "LDAC", "AAC"),
        replace(LDAC, r#""streaming":true"#, r#""streaming":"true""#),
        replace(LDAC, r#""streaming":true"#, r#""streaming":false,"streaming":true"#),
        replace(LDAC, "96000", "12000"),
    ] {
        assert_eq!(snapshot(0, &bytes), Status::Invalid);
    }
}

#[test]
fn reads_recent_status_from_the_backend_and_distinguishes_missing_file() {
    let root = std::env::temp_dir().join(format!("bluecaster-native-status-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let path = root.join("02-00-00-00-00-00.json");
    assert_eq!(read_status(&path), Status::Missing);
    std::fs::write(&path, LDAC).unwrap();
    assert_eq!(read_status(&path), Status::Streaming(Codec::Ldac, 660));
    std::fs::write(&path, vec![b' '; 4097]).unwrap();
    assert_eq!(read_status(&path), Status::Invalid);
    std::fs::remove_file(&path).unwrap();
    std::fs::remove_dir(&root).unwrap();
}

fn device(name: &str, id: u8) -> PairedDevice {
    PairedDevice {
        name: name.into(),
        class_of_device: 0x240418,
        address: [0x02, 0, 0, 0, 0, id],
        connected: false,
        remembered: true,
        authenticated: true,
    }
}

#[test]
fn restricts_discovery_and_refuses_to_guess_between_distinct_devices() {
    let others = [
        device("LE_WH-1000XM5", 1),
        device("Custom WH-1000XM5", 2),
        PairedDevice { class_of_device: 1, ..device("WH-1000XM5", 3) },
        PairedDevice { authenticated: false, ..device("WH-1000XM5", 4) },
        PairedDevice { address: [0; 6], ..device("WH-1000XM5", 5) },
    ];
    assert_eq!(select(&others), Err(SelectionError::Missing));
    let mut devices = others.to_vec();
    devices.push(device("wh-1000xm5", 6));
    devices.push(PairedDevice { connected: true, ..device("wh-1000xm5", 6) });
    assert_eq!(select(&devices), Ok(([0x02, 0, 0, 0, 0, 6], true)));
    devices.push(device("Sony WH-1000XM5", 7));
    assert_eq!(select(&devices), Err(SelectionError::Ambiguous));
}

#[test]
fn export_creates_compatible_config_without_overwriting_or_using_program_data() {
    let root = std::env::temp_dir().join(format!("bluecaster-native-test-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let protected = root.join("programdata");
    std::fs::create_dir(&protected).unwrap();
    let blocked = protected.join("settings.json");
    let target = root.join("settings.json");
    let address = [2, 0, 0, 0, 0, 0];
    assert!(write_config(&blocked, &protected, &address).is_err());
    assert!(!blocked.exists());
    assert!(write_config(&root.join("settings.json:stream"), &protected, &address).is_err());
    write_config(&target, &protected, &address).unwrap();
    assert!(write_config(&target, &protected, &[2, 0, 0, 0, 0, 1]).is_err());
    let settings: serde_json::Value = serde_json::from_slice(&std::fs::read(&target).unwrap()).unwrap();
    std::fs::remove_file(&target).unwrap();
    std::fs::remove_dir(&protected).unwrap();
    std::fs::remove_dir(&root).unwrap();
    let device = &settings["devices"]["02:00:00:00:00:00"];
    assert_eq!(device["driver"], "Ldac");
    assert_eq!(device["codec"], "LDAC");
    assert_eq!(device["allowStereo"], true);
    assert_eq!(device["adaptive"], true);
    assert_eq!(device["quality"], "SQ");
    assert_eq!(device["rate48"], true);
    assert_eq!(device["bits24"], true);
    for field in ["rate44", "rate88", "rate96", "bits16"] {
        assert_eq!(device[field], false);
    }
}
