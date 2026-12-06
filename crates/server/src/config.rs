use std::{
    env, fmt,
    path::{Path, PathBuf},
};

use anyhow::{Result, bail};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    Server,
    WindowsSingle,
}

impl Profile {
    fn as_str(self) -> &'static str {
        match self {
            Self::Server => "server",
            Self::WindowsSingle => "windows-single",
        }
    }

    fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "server" | "postgres" => Ok(Self::Server),
            "windows-single" | "single" | "sqlite" => Ok(Self::WindowsSingle),
            _ => bail!("JXC_PROFILE 仅支持 server 或 windows-single"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebMode {
    External,
    Embedded,
}

impl WebMode {
    fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "external" | "separate" => Ok(Self::External),
            "embedded" | "single" => Ok(Self::Embedded),
            _ => bail!("WEB_MODE 仅支持 external 或 embedded"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateLimitMode {
    Local,
    Redis,
}

impl RateLimitMode {
    fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "local" => Ok(Self::Local),
            "redis" => Ok(Self::Redis),
            _ => bail!("RATE_LIMIT_MODE 仅支持 local 或 redis"),
        }
    }
}

pub struct Config {
    pub profile: Profile,
    pub database_url: Option<String>,
    #[cfg_attr(not(feature = "postgres"), allow(dead_code))]
    pub database_max_connections: u32,
    #[cfg_attr(not(feature = "sqlite"), allow(dead_code))]
    pub sqlite_path: Option<PathBuf>,
    pub redis_url: Option<String>,
    #[cfg_attr(not(feature = "redis"), allow(dead_code))]
    pub redis_max_connections: usize,
    pub rate_limit_mode: RateLimitMode,
    pub web_mode: WebMode,
    pub run_migrations: bool,
    pub migrate_only: bool,
    pub host: String,
    pub port: u16,
    pub frontend_origin: String,
    pub cookie_secure: bool,
    pub session_ttl_hours: i64,
    pub bootstrap_tenant_name: String,
    pub bootstrap_admin_username: String,
    pub bootstrap_admin_password: String,
}

impl fmt::Debug for Config {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Config")
            .field("profile", &self.profile)
            .field(
                "database_url",
                &self.database_url.as_ref().map(|_| "[redacted]"),
            )
            .field("database_max_connections", &self.database_max_connections)
            .field("sqlite_path", &self.sqlite_path)
            .field("redis_url", &self.redis_url.as_ref().map(|_| "[redacted]"))
            .field("rate_limit_mode", &self.rate_limit_mode)
            .field("web_mode", &self.web_mode)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("frontend_origin", &self.frontend_origin)
            .field("cookie_secure", &self.cookie_secure)
            .field("run_migrations", &self.run_migrations)
            .field("migrate_only", &self.migrate_only)
            .finish_non_exhaustive()
    }
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let profile = Profile::parse(
            &env::var("JXC_PROFILE").unwrap_or_else(|_| default_profile().as_str().into()),
        )?;
        let database_url = env::var("DATABASE_URL")
            .ok()
            .filter(|value| !value.trim().is_empty());
        let redis_url = env::var("REDIS_URL")
            .ok()
            .filter(|value| !value.trim().is_empty());
        let sqlite_path = env::var_os("SQLITE_PATH")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(default_sqlite_path);
        let web_mode = env::var("WEB_MODE")
            .ok()
            .map(|value| WebMode::parse(&value))
            .transpose()?
            .unwrap_or(match profile {
                Profile::Server => WebMode::External,
                Profile::WindowsSingle => WebMode::Embedded,
            });
        let rate_limit_mode = env::var("RATE_LIMIT_MODE")
            .ok()
            .map(|value| RateLimitMode::parse(&value))
            .transpose()?
            .unwrap_or(if redis_url.is_some() {
                RateLimitMode::Redis
            } else {
                RateLimitMode::Local
            });

        let config = Self {
            profile,
            database_url,
            database_max_connections: env::var("DATABASE_MAX_CONNECTIONS")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(match profile {
                    Profile::Server => 20,
                    Profile::WindowsSingle => 4,
                }),
            sqlite_path,
            redis_url,
            redis_max_connections: env::var("REDIS_MAX_CONNECTIONS")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(16),
            rate_limit_mode,
            web_mode,
            run_migrations: env::var("RUN_MIGRATIONS")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(true),
            migrate_only: env::var("MIGRATE_ONLY")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(false),
            host: env::var("HOST").unwrap_or_else(|_| match profile {
                Profile::Server => "0.0.0.0".into(),
                Profile::WindowsSingle => "127.0.0.1".into(),
            }),
            port: env::var("PORT")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(3000),
            frontend_origin: env::var("FRONTEND_ORIGIN")
                .unwrap_or_else(|_| "http://127.0.0.1:3000".into()),
            cookie_secure: env::var("COOKIE_SECURE")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(false),
            session_ttl_hours: env::var("SESSION_TTL_HOURS")
                .ok()
                .and_then(|value| value.parse().ok())
                .unwrap_or(12),
            bootstrap_tenant_name: env::var("BOOTSTRAP_TENANT_NAME")
                .unwrap_or_else(|_| "默认租户".into()),
            bootstrap_admin_username: env::var("BOOTSTRAP_ADMIN_USERNAME")
                .unwrap_or_else(|_| "admin".into()),
            bootstrap_admin_password: env::var("BOOTSTRAP_ADMIN_PASSWORD")
                .unwrap_or_else(|_| "admin12345".into()),
        };
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<()> {
        match self.profile {
            Profile::Server => {
                if self.database_url.is_none() {
                    bail!("server 形态缺少 DATABASE_URL");
                }
                if self.web_mode == WebMode::Embedded {
                    #[cfg(not(feature = "embedded-web"))]
                    bail!("当前构建未启用 embedded-web feature");
                }
            }
            Profile::WindowsSingle => {
                if self.sqlite_path.is_none() {
                    bail!("windows-single 形态无法确定 SQLite 路径");
                }
                // Integration tests exercise the HTTP API without building Dioxus
                // assets. Production and release builds always keep this check.
                let allow_external_web_for_test = cfg!(feature = "test-support")
                    && env::var_os("JXC_TEST_ALLOW_EXTERNAL_WEB").is_some();
                if self.web_mode != WebMode::Embedded && !allow_external_web_for_test {
                    bail!("windows-single 形态必须使用 embedded-web");
                }
                if self.rate_limit_mode == RateLimitMode::Redis {
                    bail!("windows-single 形态必须使用进程内限流");
                }
            }
        }
        if self.rate_limit_mode == RateLimitMode::Redis {
            if self.redis_url.is_none() {
                bail!("RATE_LIMIT_MODE=redis 时缺少 REDIS_URL");
            }
            #[cfg(not(feature = "redis"))]
            bail!("当前构建未启用 redis feature");
        }
        Ok(())
    }
}

fn default_profile() -> Profile {
    #[cfg(all(
        feature = "sqlite",
        feature = "embedded-web",
        not(feature = "postgres")
    ))]
    {
        Profile::WindowsSingle
    }
    #[cfg(not(all(
        feature = "sqlite",
        feature = "embedded-web",
        not(feature = "postgres")
    )))]
    {
        Profile::Server
    }
}

fn default_sqlite_path() -> Option<PathBuf> {
    env::current_exe()
        .ok()
        .and_then(|executable| sqlite_path_for_executable(&executable))
        .or_else(|| {
            env::current_dir()
                .ok()
                .map(|directory| directory.join("jxc.db"))
        })
}

fn sqlite_path_for_executable(executable: &Path) -> Option<PathBuf> {
    executable
        .parent()
        .map(|directory| directory.join("jxc.db"))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{Profile, default_profile, sqlite_path_for_executable};

    #[test]
    fn default_profile_matches_the_release_shape() {
        #[cfg(all(
            feature = "sqlite",
            feature = "embedded-web",
            not(feature = "postgres")
        ))]
        assert_eq!(default_profile(), Profile::WindowsSingle);
        #[cfg(not(all(
            feature = "sqlite",
            feature = "embedded-web",
            not(feature = "postgres")
        )))]
        assert_eq!(default_profile(), Profile::Server);
    }

    #[test]
    fn sqlite_path_is_beside_the_executable() {
        let executable = std::path::Path::new("apps/jxc/jxc-server.exe");

        assert_eq!(
            sqlite_path_for_executable(executable),
            Some(PathBuf::from("apps/jxc/jxc.db"))
        );
    }
}
