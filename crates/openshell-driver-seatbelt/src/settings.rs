// SPDX-License-Identifier: Apache-2.0

//! Operator settings for `[openshell.drivers.seatbelt]`, read from the stdin
//! TOML table delivered by `openshell-gateway` on `serve` and `preflight`.

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

/// Configuration parsed from `[openshell.drivers.seatbelt]`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeatbeltSettings {
    /// Directory where per-sandbox workdirs, runtimes, and sockets live.
    #[serde(default)]
    pub state_dir: Option<PathBuf>,

    /// Path to the macOS `openshell-supervisor` binary.
    #[serde(default)]
    pub supervisor_bin: Option<PathBuf>,

    /// Optional explicit gateway gRPC endpoint override.
    #[serde(default)]
    pub grpc_endpoint: String,
}

impl SeatbeltSettings {
    /// Parse `[openshell.drivers.seatbelt]` from a TOML table delivered on stdin.
    pub fn from_table(table: &toml::Table) -> Result<Self> {
        let value = toml::Value::Table(table.clone());
        let mut settings: Self = value
            .try_into()
            .context("parse [openshell.drivers.seatbelt] settings")?;

        if settings.state_dir.is_none()
            && let Some(env_dir) = std::env::var_os("OPENSHELL_SEATBELT_STATE_DIR")
        {
            settings.state_dir = Some(PathBuf::from(env_dir));
        }
        if settings.supervisor_bin.is_none()
            && let Some(env_sup) = std::env::var_os("OPENSHELL_SUPERVISOR_BIN")
        {
            settings.supervisor_bin = Some(PathBuf::from(env_sup));
        }
        if let Some(sup) = &settings.supervisor_bin
            && sup.as_os_str().is_empty()
        {
            bail!("supervisor_bin must not be empty");
        }
        Ok(settings)
    }

    /// Resolve the effective state directory (`~/.local/state/openshell-seatbelt`).
    pub fn resolved_state_dir(&self) -> Result<PathBuf> {
        if let Some(dir) = &self.state_dir {
            return Ok(dir.clone());
        }
        let base = std::env::var_os("XDG_STATE_HOME").map_or_else(
            || {
                std::env::var_os("HOME")
                    .map(|h| PathBuf::from(h).join(".local/state"))
                    .context("HOME is not set")
            },
            |p| Ok(PathBuf::from(p)),
        )?;
        Ok(base.join("openshell-seatbelt"))
    }

    /// Resolve the `openshell-supervisor` binary path (sibling binary first, else `PATH`).
    pub fn resolved_supervisor_bin(&self) -> PathBuf {
        if let Some(bin) = &self.supervisor_bin {
            return bin.clone();
        }
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join("openshell-supervisor")))
            .filter(|path| path.is_file())
            .unwrap_or_else(|| PathBuf::from("openshell-supervisor"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_empty_and_populated_driver_tables() {
        let empty = toml::Table::new();
        let parsed = SeatbeltSettings::from_table(&empty).unwrap();
        assert!(parsed.grpc_endpoint.is_empty());

        let populated: toml::Table = r#"
            state_dir = "/tmp/openshell-seatbelt"
            supervisor_bin = "/opt/homebrew/bin/openshell-supervisor"
            grpc_endpoint = "https://127.0.0.1:17670"
        "#
        .parse()
        .unwrap();
        let parsed = SeatbeltSettings::from_table(&populated).unwrap();
        assert_eq!(
            parsed.state_dir,
            Some(PathBuf::from("/tmp/openshell-seatbelt"))
        );
        assert_eq!(parsed.grpc_endpoint, "https://127.0.0.1:17670");
    }

    #[test]
    fn rejects_unknown_keys() {
        let bad: toml::Table = "unknown_key = true\n".parse().unwrap();
        assert!(SeatbeltSettings::from_table(&bad).is_err());
    }
}
