use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=assets/agents");
    // Compile small icons into the binary. The desktop app never loads full-size art.
    let mut agents = Vec::new();
    for file in fs::read_dir("assets/agents").unwrap() {
        let path = file.unwrap().path();
        if path.extension().and_then(|v| v.to_str()) != Some("png") {
            continue;
        }
        let name = path.file_stem().unwrap().to_str().unwrap();
        assert!(name.bytes().all(|b| b.is_ascii_lowercase()));
        let icon =
            image::open(&path)
                .unwrap()
                .resize_exact(96, 96, image::imageops::FilterType::Lanczos3);
        icon.save(out.join(format!("{name}.png"))).unwrap();
        agents.push(format!(
            r#"("{name}", include_bytes!(concat!(env!("OUT_DIR"), "/{name}.png")) as &[u8])"#
        ));
    }
    agents.sort();
    fs::write(out.join("agents.rs"), format!("&[{}]", agents.join(","))).unwrap();

    println!("cargo:rerun-if-changed=assets/ranks");
    let mut ranks = Vec::new();
    for file in fs::read_dir("assets/ranks").unwrap() {
        let path = file.unwrap().path();
        if path.extension().and_then(|v| v.to_str()) != Some("png") {
            continue;
        }
        let name = path.file_stem().unwrap().to_str().unwrap();
        let tier = rank_tier(name).unwrap_or_else(|| panic!("unknown rank asset: {name}"));
        let icon =
            image::open(&path)
                .unwrap()
                .resize_exact(64, 64, image::imageops::FilterType::Lanczos3);
        icon.save(out.join(format!("rank_{name}.png"))).unwrap();
        ranks.push((
            tier,
            format!(
                r#"({tier}u8, include_bytes!(concat!(env!("OUT_DIR"), "/rank_{name}.png")) as &[u8])"#
            ),
        ));
    }
    ranks.sort_by_key(|(tier, _)| *tier);
    let rank_entries: Vec<_> = ranks.into_iter().map(|(_, entry)| entry).collect();
    fs::write(
        out.join("ranks.rs"),
        format!("&[{}]", rank_entries.join(",")),
    )
    .unwrap();

    println!("cargo:rerun-if-changed=assets/icon.png");
    if env::var("TARGET").as_deref() != Ok("x86_64-pc-windows-gnu") {
        return;
    }
    // Windows accepts a PNG image in a 256 x 256 ICO directory entry.
    let png = include_bytes!("assets/icon.png");
    let mut ico = vec![0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 1, 0, 32, 0];
    ico.extend_from_slice(&(png.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());
    ico.extend_from_slice(png);
    fs::write(out.join("ruvealer.ico"), ico).unwrap();
    fs::write(out.join("icon.rc"), "1 ICON \"ruvealer.ico\"\n").unwrap();
    let status = Command::new("windres")
        .current_dir(&out)
        .args(["icon.rc", "-O", "coff", "-o", "icon.o"])
        .status();
    if status.is_ok_and(|s| s.success()) {
        println!("cargo:rustc-link-arg={}", out.join("icon.o").display());
    } else {
        println!("cargo:warning=Could not build Windows icon, continuing without it");
    }
}

fn rank_tier(name: &str) -> Option<u8> {
    match name {
        "unranked" => return Some(0),
        "radiant" => return Some(27),
        _ => {}
    }
    let (group, div) = name.rsplit_once('_')?;
    let base = match group {
        "iron" => 3,
        "bronze" => 6,
        "silver" => 9,
        "gold" => 12,
        "platinum" => 15,
        "diamond" => 18,
        "ascendant" => 21,
        "immortal" => 24,
        _ => return None,
    };
    let offset = match div {
        "1" => 0,
        "2" => 1,
        "3" => 2,
        _ => return None,
    };
    Some(base + offset)
}
