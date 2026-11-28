use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed=JXC_WEB_DIST");
    if env::var_os("CARGO_FEATURE_EMBEDDED_WEB").is_none() {
        return;
    }

    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let workspace_dir = manifest_dir
        .parent()
        .and_then(Path::parent)
        .expect("workspace dir")
        .to_path_buf();
    let dist = env::var_os("JXC_WEB_DIST")
        .map(PathBuf::from)
        .unwrap_or_else(|| workspace_dir.join("target/dx/jxc-web/release/web/public"));
    println!("cargo::rerun-if-changed={}", dist.display());

    let index = dist.join("index.html");
    println!("cargo::rerun-if-changed={}", index.display());
    if !index.is_file() {
        panic!(
            "未找到内嵌 Web 产物 {}。请先执行 `dx build --platform web --release`，或设置 JXC_WEB_DIST。",
            index.display()
        );
    }

    let mut files = Vec::new();
    collect_files(&dist, &mut files);
    files.sort();
    let mut generated = String::from("pub static EMBEDDED_ASSETS: &[(&str, &[u8])] = &[\n");
    for path in files {
        let relative = path
            .strip_prefix(&dist)
            .expect("asset under dist")
            .to_string_lossy()
            .replace('\\', "/");
        let absolute = path.to_string_lossy().into_owned();
        generated.push_str(&format!(
            "    ({relative:?}, include_bytes!({absolute:?})),\n"
        ));
    }
    generated.push_str("];\n");
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    fs::write(out_dir.join("embedded_assets.rs"), generated).expect("write embedded assets");
}

use std::path::Path;

fn collect_files(directory: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).expect("read web dist") {
        let entry = entry.expect("web dist entry");
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, files);
        } else if path.is_file() {
            files.push(path);
        }
    }
}
