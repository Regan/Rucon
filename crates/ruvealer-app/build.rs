use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

struct ResizeJob {
    src: PathBuf,
    dst: PathBuf,
    size: u32,
}

fn main() {
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let assets_dir = manifest_dir.join("../../assets");
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());

    let mut jobs = Vec::new();
    collect_agents(&assets_dir.join("agents"), &out_dir, &mut jobs);
    collect_ranks(&assets_dir.join("ranks"), &out_dir, &mut jobs);
    run_resize_jobs(&jobs);
    embed_windows_icon(&assets_dir.join("icon.png"), &out_dir);
}

fn collect_agents(dir: &Path, out: &Path, jobs: &mut Vec<ResizeJob>) {
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut entries = Vec::new();
    for file in fs::read_dir(dir).unwrap() {
        let path = file.unwrap().path();
        if path.extension().and_then(|v| v.to_str()) != Some("png") {
            continue;
        }
        let name = path.file_stem().unwrap().to_str().unwrap();
        assert!(name.bytes().all(|b| b.is_ascii_lowercase()));
        let dst = out.join(format!("agent_{name}.png"));
        entries.push(format!(
            r#"("{name}", include_bytes!(concat!(env!("OUT_DIR"), "/agent_{name}.png")) as &[u8])"#
        ));
        jobs.push(ResizeJob {
            src: path,
            dst,
            size: 96,
        });
    }
    entries.sort();
    fs::write(out.join("agents.rs"), format!("&[{}]", entries.join(","))).unwrap();
}

fn collect_ranks(dir: &Path, out: &Path, jobs: &mut Vec<ResizeJob>) {
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut entries = Vec::new();
    for file in fs::read_dir(dir).unwrap() {
        let path = file.unwrap().path();
        if path.extension().and_then(|v| v.to_str()) != Some("png") {
            continue;
        }
        let name = path.file_stem().unwrap().to_str().unwrap();
        let tier = rank_tier(name).unwrap_or_else(|| panic!("unknown rank asset: {name}"));
        let dst = out.join(format!("rank_{name}.png"));
        entries.push((
            tier,
            format!(
                r#"({tier}u8, include_bytes!(concat!(env!("OUT_DIR"), "/rank_{name}.png")) as &[u8])"#
            ),
        ));
        jobs.push(ResizeJob {
            src: path,
            dst,
            size: 64,
        });
    }
    entries.sort_by_key(|(tier, _)| *tier);
    let formatted: Vec<_> = entries.into_iter().map(|(_, s)| s).collect();
    fs::write(out.join("ranks.rs"), format!("&[{}]", formatted.join(","))).unwrap();
}

fn run_resize_jobs(jobs: &[ResizeJob]) {
    if jobs.is_empty() {
        return;
    }
    let workers = thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(jobs.len());
    let next = AtomicUsize::new(0);
    thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let idx = next.fetch_add(1, Ordering::Relaxed);
                    let Some(job) = jobs.get(idx) else {
                        return;
                    };
                    let icon = image::open(&job.src).unwrap().resize_exact(
                        job.size,
                        job.size,
                        image::imageops::FilterType::Lanczos3,
                    );
                    icon.save(&job.dst).unwrap();
                }
            });
        }
    });
}

fn embed_windows_icon(icon_png: &Path, out: &Path) {
    println!("cargo:rerun-if-changed={}", icon_png.display());
    if env::var("TARGET").as_deref() != Ok("x86_64-pc-windows-gnu") {
        return;
    }
    let png = fs::read(icon_png).unwrap();
    let mut ico = vec![0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 1, 0, 32, 0];
    ico.extend_from_slice(&(png.len() as u32).to_le_bytes());
    ico.extend_from_slice(&22u32.to_le_bytes());
    ico.extend_from_slice(&png);
    fs::write(out.join("ruvealer.ico"), ico).unwrap();
    fs::write(out.join("icon.rc"), "1 ICON \"ruvealer.ico\"\n").unwrap();

    let status = Command::new("windres")
        .current_dir(out)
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
