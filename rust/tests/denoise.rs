use std::{
    fs,
    io::{Read, Write},
    process::{Command, Stdio},
};

#[test]
fn native_quality_worker_streams_and_rejects_invalid_strength() {
    let root = std::env::temp_dir().join(format!("onebox-denoise-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let plugin = "AudioStudio/Native/deep_filter_ladspa.dll";
    fs::create_dir_all(root.join("AudioStudio/Native")).unwrap();
    fs::copy(format!("../src/{plugin}"), root.join(plugin)).unwrap();
    let app = root.join("OneBox.exe");
    fs::copy(env!("CARGO_BIN_EXE_OneBox"), &app).unwrap();
    for invalid in [false, true] {
        let mut child = Command::new(&app)
            .arg("--audio-denoise-worker")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        let mut len = [0; 4];
        output.read_exact(&mut len).unwrap();
        assert_eq!(i32::from_le_bytes(len), 480);
        let mut packet = [0u8; 1924];
        for strength in [0.0f32, 0.5, 1.0] {
            packet[..4].copy_from_slice(&strength.to_le_bytes());
            input.write_all(&packet).unwrap();
            let mut data = [0; 1920];
            output.read_exact(&mut data).unwrap();
            assert!(
                data.as_chunks::<4>()
                    .0
                    .iter()
                    .all(|&n| f32::from_le_bytes(n).is_finite())
            );
        }
        if invalid {
            packet[..4].copy_from_slice(&f32::NAN.to_le_bytes());
            input.write_all(&packet).unwrap();
        } else {
            input.write_all(&packet[..123]).unwrap();
        }
        drop(input);
        assert_eq!(
            child.wait().unwrap().code(),
            Some(if invalid { 4 } else { 0 })
        );
    }
    fs::remove_dir_all(root).unwrap();
}
