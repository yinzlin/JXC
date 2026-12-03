use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

const USAGE: &str = "用法：jxc-server.exe backup [--database <jxc.db>] --output <backup.db>";

pub async fn run(arguments: &[String]) -> Result<()> {
    let mut database = None;
    let mut output = None;
    let mut index = 0;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--database" => {
                database = Some(PathBuf::from(argument_value(
                    arguments,
                    &mut index,
                    "--database",
                )?));
            }
            "--output" => {
                output = Some(PathBuf::from(argument_value(
                    arguments, &mut index, "--output",
                )?));
            }
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            other => bail!("未知备份参数：{other}\n{USAGE}"),
        }
        index += 1;
    }
    let output = output.context(USAGE)?;
    let database = database.unwrap_or_else(default_database_path);
    let backup_path = backup_database(&database, &output).await?;
    println!("SQLite 备份完成：{}", backup_path.display());
    Ok(())
}

pub async fn backup_database(database: &Path, output: &Path) -> Result<PathBuf> {
    if !database.is_file() {
        bail!("源数据库不存在：{}", database.display());
    }
    if output.exists() {
        bail!("备份目标已存在，请使用新文件名：{}", output.display());
    }
    if let Some(parent) = output.parent().filter(|path| !path.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("无法创建备份目录：{}", parent.display()))?;
    }
    let database = database.canonicalize().context("无法解析源数据库路径")?;
    let output_absolute = if output.is_absolute() {
        output.to_path_buf()
    } else {
        std::env::current_dir()
            .context("无法获取当前工作目录")?
            .join(output)
    };
    let options = SqliteConnectOptions::new()
        .filename(&database)
        .create_if_missing(false)
        .busy_timeout(std::time::Duration::from_secs(30));
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .with_context(|| format!("无法打开源数据库：{}", database.display()))?;
    // VACUUM INTO 在读取事务的一致快照中生成独立数据库，包含 WAL 中已提交的数据。
    sqlx::query("VACUUM INTO ?")
        .bind(output_absolute.to_string_lossy().as_ref())
        .execute(&pool)
        .await
        .with_context(|| format!("无法创建备份：{}", output_absolute.display()))?;
    let result: String = sqlx::query_scalar("PRAGMA quick_check")
        .fetch_one(&pool)
        .await
        .context("无法校验源数据库")?;
    pool.close().await;
    if result != "ok" {
        bail!("源数据库完整性检查失败：{result}");
    }
    verify_backup(&output_absolute).await?;
    Ok(output_absolute)
}

async fn verify_backup(path: &Path) -> Result<()> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(false)
        .read_only(true);
    let pool = SqlitePool::connect_with(options)
        .await
        .with_context(|| format!("无法打开备份文件：{}", path.display()))?;
    let result: String = sqlx::query_scalar("PRAGMA quick_check")
        .fetch_one(&pool)
        .await
        .context("无法校验备份文件")?;
    pool.close().await;
    if result != "ok" {
        bail!("备份文件完整性检查失败：{result}");
    }
    Ok(())
}

fn argument_value<'a>(arguments: &'a [String], index: &mut usize, name: &str) -> Result<&'a str> {
    *index += 1;
    arguments
        .get(*index)
        .map(String::as_str)
        .filter(|value| !value.starts_with("--"))
        .with_context(|| format!("{name} 缺少参数值"))
}

fn default_database_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("jxc.db")
}

#[cfg(test)]
mod tests {
    use super::argument_value;

    #[test]
    fn parses_backup_arguments() {
        let arguments = vec!["--database".into(), "source.db".into(), "--output".into()];
        let mut index = 0;
        assert_eq!(
            argument_value(&arguments, &mut index, "--database").unwrap(),
            "source.db"
        );
        assert!(argument_value(&arguments, &mut index, "--output").is_err());
    }
}
