//! Generate the panel's purple mark at each shell icon size. Write standard
//! Win32 RT_ICON / RT_GROUP_ICON entries so building does not require rc.exe.
use std::{env, fs, path::PathBuf};
fn rounded(x: f64, y: f64, w: f64, r: f64) -> bool {
    let dx = (x.abs() - w + r).max(0.);
    let dy = (y.abs() - w + r).max(0.);
    dx * dx + dy * dy <= r * r
}
fn pixel(x: f64, y: f64) -> [u32; 4] {
    if rounded(x - 2.5, y - 2.5, 2.5, 1.5) {
        [0xd3, 0xd1, 0xff, 255]
    } else if rounded(x, y, 5., 3.) {
        [0x17, 0x15, 0x1f, 255]
    } else if rounded(x, y, 9., 5.) {
        [0x8e, 0x8c, 0xd8, 255]
    } else {
        [0; 4]
    }
}
fn icon(width: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    for word in [
        40,
        width,
        width * 2,
        32 << 16 | 1,
        0,
        width * width * 4,
        0,
        0,
        0,
        0,
    ] {
        bytes.extend(word.to_le_bytes());
    }
    for y in (0..width).rev() {
        for x in 0..width {
            let coordinate = |v| (v as f64 + 0.5) * 18. / (width * 4) as f64 - 9.;
            let mut total = [0; 4];
            for sy in y * 4..y * 4 + 4 {
                for sx in x * 4..x * 4 + 4 {
                    let rgba = pixel(coordinate(sx), coordinate(sy));
                    for i in 0..4 {
                        total[i] += rgba[i];
                    }
                }
            }
            let [r, g, b, a] = total;
            let samples = (a / 255).max(1);
            bytes.extend([
                (b / samples) as u8,
                (g / samples) as u8,
                (r / samples) as u8,
                (a / 16) as u8,
            ]);
        }
    }
    bytes.resize(bytes.len() + (width.div_ceil(32) * 4 * width) as usize, 0);
    bytes
}
fn record(res: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    res.extend((data.len() as u32).to_le_bytes());
    res.extend(32u32.to_le_bytes());
    for v in [
        0xffff,
        kind,
        0xffff,
        id,
        0,
        0,
        if kind == 0 { 0 } else { 0x1030 },
        0,
        0,
        0,
        0,
        0,
    ] {
        res.extend(v.to_le_bytes())
    }
    res.extend(data);
    res.resize(res.len().next_multiple_of(4), 0);
}
// Windows version blocks are DWORD-aligned. Strings count UTF-16 units,
// while binary values count bytes. Use Cargo's version for all three files.
fn version_block(key: &str, value: &[u8], text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let mut data = vec![0, 0];
    let length = value.len() as u16;
    data.extend((if text { length / 2 } else { length }).to_le_bytes());
    data.extend(u16::from(text).to_le_bytes());
    data.extend(wide(key));
    data.resize(data.len().next_multiple_of(4), 0);
    data.extend(value);
    for child in children {
        data.resize(data.len().next_multiple_of(4), 0);
        data.extend(child);
    }
    let size = u16::try_from(data.len()).unwrap();
    data[..2].copy_from_slice(&size.to_le_bytes());
    data
}
fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}
fn version_info(name: &str) -> Vec<u8> {
    let version = env!("CARGO_PKG_VERSION");
    let number = |s: &str| u32::from(s.parse::<u16>().unwrap());
    let ms =
        number(env!("CARGO_PKG_VERSION_MAJOR")) << 16 | number(env!("CARGO_PKG_VERSION_MINOR"));
    let ls = number(env!("CARGO_PKG_VERSION_PATCH")) << 16;
    let fixed: Vec<u8> = [
        0xfeef04bd, 0x10000, ms, ls, ms, ls, 0x3f, 0, 0x40004, 1, 0, 0, 0,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    let fields = [
        ("FileDescription", name),
        ("OriginalFilename", name),
        ("ProductName", "OneBox"),
        ("CompanyName", "OneT1er"),
        ("FileVersion", version),
        ("ProductVersion", version),
    ]
    .map(|(k, v)| version_block(k, &wide(v), true, &[]));
    let strings = version_block("040904B0", &[], true, &fields);
    let translation = version_block("Translation", &[9, 4, 0xb0, 4], false, &[]);
    version_block(
        "VS_VERSION_INFO",
        &fixed,
        false,
        &[
            version_block("StringFileInfo", &[], true, &[strings]),
            version_block("VarFileInfo", &[], true, &[translation]),
        ],
    )
}
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/OneBox.manifest");
    let sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256];
    let mut res = vec![];
    let mut ico = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut payload = vec![];
    record(&mut res, 0, 0, &[]);
    let mut group = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    for (index, width) in sizes.into_iter().enumerate() {
        let id = index as u16 + 1;
        let data = icon(width);
        ico.extend([width as u8, width as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend((data.len() as u32).to_le_bytes());
        ico.extend(((6 + 16 * sizes.len() + payload.len()) as u32).to_le_bytes());
        payload.extend_from_slice(&data);
        record(&mut res, 3, id, &data);
        group.extend([width as u8, width as u8, 0, 0, 1, 0, 32, 0]);
        group.extend((data.len() as u32).to_le_bytes());
        group.extend(id.to_le_bytes());
    }
    record(&mut res, 14, 1, &group);
    let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("OneBox.res");
    ico.extend(payload);
    fs::write(path.with_extension("ico"), ico).unwrap();
    for (bin, filename) in [
        ("OneBox", "OneBox.exe"),
        ("OneBoxHardware", "OneBox.Hardware.exe"),
        ("OneBoxService", "OneBox.Service.exe"),
    ] {
        let mut resources = Vec::new();
        if bin == "OneBox" {
            resources.extend_from_slice(&res);
            // RT_MANIFEST, CREATEPROCESS_MANIFEST_RESOURCE_ID. Only the UI
            // opts into the segment heap for transient chart allocations.
            record(
                &mut resources,
                24,
                1,
                include_bytes!("assets/OneBox.manifest"),
            );
        } else {
            record(&mut resources, 0, 0, &[]);
        }
        record(&mut resources, 16, 1, &version_info(filename));
        let output = path.with_file_name(format!("{bin}.res"));
        fs::write(&output, resources).unwrap();
        println!("cargo:rustc-link-arg-bin={bin}={}", output.display());
    }
}
