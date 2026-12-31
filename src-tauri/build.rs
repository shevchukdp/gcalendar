use std::fs;
use std::path::PathBuf;

fn main() {
    if let (Ok(out_dir), Ok(manifest_dir)) = (
        std::env::var("OUT_DIR"),
        std::env::var("CARGO_MANIFEST_DIR"),
    ) {
        let out_path = PathBuf::from(out_dir);
        if let Some(profile_dir) = out_path
            .ancestors()
            .find(|d| d.file_name().is_some_and(|n| n == "build"))
            .and_then(|b| b.parent())
        {
            let src_dll = profile_dir.join("deskband11lib.dll");
            if src_dll.is_file() {
                let res_dir = PathBuf::from(manifest_dir).join("resources");
                let _ = fs::create_dir_all(&res_dir);
                let dst_dll = res_dir.join("deskband11lib.dll");
                let needs_copy = match (fs::metadata(&src_dll), fs::metadata(&dst_dll)) {
                    (Ok(s), Ok(d)) => s.len() != d.len(),
                    (Ok(_), Err(_)) => true,
                    _ => false,
                };
                if needs_copy {
                    let _ = fs::copy(&src_dll, &dst_dll);
                }
            }
        }
    }
    // Windows builds copy the real deskband11lib.dll produced by the Windows-only
    // dependency build script. Linux/macOS builds never compile that dependency,
    // so create an empty placeholder to satisfy tauri-build resource validation.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        if let Ok(manifest_dir) = std::env::var("CARGO_MANIFEST_DIR") {
            let res_dir = PathBuf::from(manifest_dir).join("resources");
            let dst_dll = res_dir.join("deskband11lib.dll");
            if !dst_dll.is_file() {
                let _ = fs::create_dir_all(&res_dir);
                let _ = fs::write(&dst_dll, b"");
            }
        }
    }
    println!("cargo:rerun-if-changed=resources/deskband11lib.dll");
    tauri_build::build()
}
