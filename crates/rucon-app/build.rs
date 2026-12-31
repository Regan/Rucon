use std::{
    env, fs,
    num::NonZero,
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

fn png_files(dir: &Path) -> impl Iterator<Item = PathBuf> {
    println!("cargo:rerun-if-changed={}", dir.display());
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().and_then(|v| v.to_str()) == Some("png"))
        .inspect(|path| println!("cargo:rerun-if-changed={}", path.display()))
}

fn collect_agents(dir: &Path, out: &Path, jobs: &mut Vec<ResizeJob>) {
    let mut entries = Vec::new();
    for path in png_files(dir) {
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
    let mut entries = Vec::new();
    for path in png_files(dir) {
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
        .map_or(4, NonZero::get)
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
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");
    let original_png = fs::read(icon_png).unwrap();
    let img = image::load_from_memory(&original_png).unwrap();
    let tray = img
        .resize_exact(32, 32, image::imageops::FilterType::Lanczos3)
        .to_rgba8()
        .into_raw();
    fs::write(out.join("tray_icon.rgba"), tray).unwrap();

    let target = env::var("TARGET").unwrap_or_default();
    if target != "x86_64-pc-windows-gnu" && target != "x86_64-pc-windows-msvc" {
        return;
    }
    let ico = build_multi_size_ico(&img, &original_png);
    fs::write(out.join("rucon.ico"), ico).unwrap();
    fs::write(out.join("icon.rc"), render_windows_rc()).unwrap();

    if target == "x86_64-pc-windows-gnu" {
        let status = Command::new("windres")
            .current_dir(out)
            .args(["icon.rc", "-O", "coff", "-o", "icon.o"])
            .status();
        if status.is_ok_and(|s| s.success()) {
            println!(
                "cargo:rustc-link-arg-bin=rucon={}",
                out.join("icon.o").display()
            );
        } else {
            println!("cargo:warning=Could not build Windows icon, continuing without it");
        }
    } else {
        let res_path = out.join("icon.res");
        let run_rc = |rc: &Path| {
            Command::new(rc)
                .current_dir(out)
                .args(["/nologo", "/fo", "icon.res", "icon.rc"])
                .status()
        };
        let status = match run_rc(Path::new("rc.exe")) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                find_msvc_rc().map(|rc| run_rc(&rc))
            }
            other => Some(other),
        };
        if matches!(status, Some(Ok(s)) if s.success()) {
            println!("cargo:rustc-link-arg-bin=rucon={}", res_path.display());
        } else {
            println!(
                "cargo:warning=Could not build Windows icon with rc.exe, continuing without it"
            );
        }
    }
}

fn render_windows_rc() -> String {
    let version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let major = env::var("CARGO_PKG_VERSION_MAJOR").unwrap_or_else(|_| "0".into());
    let minor = env::var("CARGO_PKG_VERSION_MINOR").unwrap_or_else(|_| "0".into());
    let patch = env::var("CARGO_PKG_VERSION_PATCH").unwrap_or_else(|_| "0".into());
    format!(
        r#"1 ICON "rucon.ico"
1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "FileDescription", "Rucon - VALORANT Match Tracker and Overlay"
      VALUE "FileVersion", "{version}.0"
      VALUE "InternalName", "rucon"
      VALUE "LegalCopyright", "Copyright (c) 2026 Regan"
      VALUE "OriginalFilename", "rucon.exe"
      VALUE "ProductName", "Rucon"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    )
}

fn build_multi_size_ico(img: &image::DynamicImage, original_png: &[u8]) -> Vec<u8> {
    const SIZES: &[u32] = &[16, 32, 48, 256];

    let mut payloads: Vec<(u32, Vec<u8>)> = Vec::with_capacity(SIZES.len());
    for &dim in SIZES {
        let bytes = if dim == 256 && img.width() == 256 && img.height() == 256 {
            original_png.to_vec()
        } else {
            let resized = img.resize_exact(dim, dim, image::imageops::FilterType::Lanczos3);
            let mut buf = std::io::Cursor::new(Vec::new());
            resized.write_to(&mut buf, image::ImageFormat::Png).unwrap();
            buf.into_inner()
        };
        payloads.push((dim, bytes));
    }

    let count = u16::try_from(payloads.len()).unwrap();
    let mut ico = Vec::with_capacity(
        6 + 16 * payloads.len() + payloads.iter().map(|(_, b)| b.len()).sum::<usize>(),
    );
    // ICONDIR header: reserved (0), type (1 = icon), image count.
    ico.extend_from_slice(&[0, 0, 1, 0]);
    ico.extend_from_slice(&count.to_le_bytes());

    let mut offset = u32::try_from(6 + 16 * payloads.len()).unwrap();
    for (dim, bytes) in &payloads {
        let dim_byte = if *dim >= 256 { 0 } else { *dim as u8 };
        let len = u32::try_from(bytes.len()).expect("icon PNG exceeds 4 GiB");
        ico.extend_from_slice(&[dim_byte, dim_byte, 0, 0]);
        ico.extend_from_slice(&1u16.to_le_bytes()); // color planes
        ico.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        ico.extend_from_slice(&len.to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset = offset.checked_add(len).expect("icon size overflow");
    }
    for (_, bytes) in payloads {
        ico.extend_from_slice(&bytes);
    }
    ico
}

fn parse_sdk_version(name: &str) -> Vec<u32> {
    name.split('.')
        .map(|part| part.parse::<u32>().unwrap_or(0))
        .collect()
}

fn find_msvc_rc() -> Option<PathBuf> {
    let pf86 = env::var_os("ProgramFiles(x86)")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files (x86)"));
    let bin_root = pf86.join(r"Windows Kits\10\bin");
    let mut candidates: Vec<(Vec<u32>, PathBuf)> = fs::read_dir(bin_root)
        .ok()?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name().into_string().ok()?;
            let rc = entry.path().join(r"x64\rc.exe");
            rc.is_file().then_some((parse_sdk_version(&name), rc))
        })
        .collect();
    candidates.sort_by(|a, b| a.0.cmp(&b.0));
    candidates.pop().map(|(_, path)| path)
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
