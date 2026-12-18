//! AC-1 / TR-18.2 architecture guard.
//!
//! This test intentionally uses only `std` so it runs without a database or
//! extra test dependencies. It checks the workspace manifests and source
//! layering; semantic review of handler/use-case placement remains a separate
//! human review activity.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root")
}

fn crate_dir(root: &Path, crate_name: &str) -> PathBuf {
    if crate_name == "jxc-sample-industry" {
        root.join("extensions/sample-industry")
    } else {
        root.join("crates")
            .join(crate_name.trim_start_matches("jxc-"))
    }
}

fn internal_dependencies(root: &Path, crate_name: &str) -> BTreeSet<String> {
    let manifest = crate_dir(root, crate_name).join("Cargo.toml");
    let text = fs::read_to_string(&manifest)
        .unwrap_or_else(|error| panic!("read {}: {error}", manifest.display()));
    let mut dependencies = BTreeSet::new();
    let mut in_dependencies = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_dependencies = trimmed == "[dependencies]";
            continue;
        }
        if in_dependencies
            && !trimmed.is_empty()
            && !trimmed.starts_with('#')
            && let Some((name, _)) = trimmed.split_once('=')
        {
            let name = name.trim();
            if name.starts_with("jxc-") {
                dependencies.insert(name.to_string());
            }
        }
    }
    dependencies
}

fn rust_sources(directory: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut stack = vec![directory.to_path_buf()];
    while let Some(path) = stack.pop() {
        for entry in
            fs::read_dir(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
        {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                files.push(path);
            }
        }
    }
    files
}

fn source_texts(root: &Path, crate_name: &str) -> Vec<(PathBuf, String)> {
    rust_sources(&crate_dir(root, crate_name).join("src"))
        .into_iter()
        .map(|path| {
            let text = fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
            (path, text)
        })
        .collect()
}

#[test]
fn internal_crate_dependencies_fix_the_hexagonal_direction() {
    let root = workspace_root();
    let expected = [
        ("jxc-domain", vec![]),
        ("jxc-contracts", vec!["jxc-domain"]),
        ("jxc-application", vec!["jxc-contracts", "jxc-domain"]),
        (
            "jxc-infrastructure",
            vec!["jxc-application", "jxc-contracts", "jxc-domain"],
        ),
        ("jxc-web", vec!["jxc-contracts"]),
        (
            "jxc-server",
            vec![
                "jxc-application",
                "jxc-contracts",
                "jxc-domain",
                "jxc-infrastructure",
                "jxc-sample-industry",
            ],
        ),
        ("jxc-sample-industry", vec!["jxc-application", "jxc-domain"]),
    ];

    for (crate_name, allowed) in expected {
        let actual = internal_dependencies(&root, crate_name);
        let allowed: BTreeSet<String> = allowed.into_iter().map(str::to_string).collect();
        assert_eq!(
            actual, allowed,
            "{crate_name} 的内部依赖偏离既定六边形方向；如需新增依赖，必须在架构评审后显式更新此测试"
        );
    }
}

#[test]
fn domain_application_and_contracts_do_not_depend_on_io_frameworks() {
    let root = workspace_root();
    let forbidden = [
        "sqlx::",
        "axum::",
        "redis::",
        "dioxus::",
        "tower_http::",
        "jxc_infrastructure::",
        "jxc_server::",
        "jxc_web::",
    ];

    for crate_name in ["jxc-domain", "jxc-application", "jxc-contracts"] {
        for (path, text) in source_texts(&root, crate_name) {
            for marker in forbidden {
                assert!(
                    !text.contains(marker),
                    "{} 不应在 {} 中出现 {marker}",
                    crate_name,
                    path.display()
                );
            }
        }
    }
}

#[test]
fn business_layer_has_no_postgres_or_sqlite_feature_branches() {
    let root = workspace_root();
    for crate_name in ["jxc-domain", "jxc-application", "jxc-contracts"] {
        let manifest = fs::read_to_string(crate_dir(&root, crate_name).join("Cargo.toml")).unwrap();
        assert!(
            !manifest.contains("postgres =") && !manifest.contains("sqlite ="),
            "{crate_name} 不得声明数据库引擎 feature"
        );

        for (path, text) in source_texts(&root, crate_name) {
            let compact: String = text
                .chars()
                .filter(|character| !character.is_whitespace())
                .collect();
            for marker in [
                "cfg(feature=\"postgres\")",
                "cfg(feature=\"sqlite\")",
                "cfg(feature=\"redis\")",
            ] {
                assert!(
                    !compact.contains(marker),
                    "{} 的业务层不得包含引擎分支 {marker}：{}",
                    crate_name,
                    path.display()
                );
            }
        }
    }
}

#[test]
fn only_composition_and_maintenance_cli_entrypoints_use_database_adapters() {
    let root = workspace_root();
    // `backup` and `importer` are standalone CLI entrypoints, not HTTP request
    // handlers. They intentionally open SQLite directly for offline
    // maintenance; all runtime HTTP adapters are assembled in composition.rs.
    let maintenance_cli = ["backup.rs", "importer.rs", "sqlite_to_pg.rs"];
    for (path, text) in source_texts(&root, "jxc-server") {
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        let is_composition = file_name == "composition.rs";
        let is_maintenance_cli = maintenance_cli.contains(&file_name);
        if !is_composition && !is_maintenance_cli {
            assert!(
                !text.contains("jxc_infrastructure::")
                    && !text.contains("use jxc_infrastructure")
                    && !text.contains("sqlx::"),
                "HTTP/server 模块不得直接选择数据库适配器；违规位置：{}",
                path.display()
            );
        }
    }
}
