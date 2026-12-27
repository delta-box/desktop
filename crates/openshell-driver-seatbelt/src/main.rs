// SPDX-License-Identifier: Apache-2.0

//! `openshell-driver-seatbelt` — macOS host-native Seatbelt compute driver and
//! isolation backend for `OpenShell`.

mod serve;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::Parser;
use openshell_core::VERSION;
use openshell_driver_seatbelt::auth::EphemeralTlsBundle;
use openshell_driver_seatbelt::compute_driver::{
    ComputeDriverConfig, DEFAULT_ADMISSION_POLICY_ACK, DeltaboxComputeDriver, serve_uds,
};
use openshell_driver_seatbelt::isolation_backend::{
    BoundaryRegistry, DeltaboxIsolationBackend, serve_tls_uds,
};
use openshell_driver_seatbelt::settings::SeatbeltSettings;
use tracing::info;
use tracing_subscriber::EnvFilter;

#[derive(Parser, Debug)]
#[command(
    name = "openshell-driver-seatbelt",
    version = VERSION,
    about = "macOS Seatbelt compute driver and isolation backend for OpenShell"
)]
struct StandaloneArgs {
    /// Driver name reported to `OpenShell` gateway.
    #[arg(long, default_value = "seatbelt")]
    driver_name: String,

    /// Unix socket path for the `ComputeDriver` gRPC service.
    #[arg(long)]
    compute_socket: Option<PathBuf>,

    /// Unix socket path for the TLS 1.3 `IsolationBackend` + `SandboxProtocol` service.
    #[arg(long)]
    isolation_socket: Option<PathBuf>,

    /// Directory where per-sandbox workdirs, runtimes, and sockets live.
    #[arg(long)]
    state_dir: Option<PathBuf>,

    /// Path to the macOS `openshell-supervisor` binary.
    #[arg(long, env = "OPENSHELL_SUPERVISOR_BIN")]
    supervisor_bin: Option<PathBuf>,

    /// `OpenShell` gateway gRPC endpoint passed to each supervisor.
    #[arg(long, default_value = "https://127.0.0.1:17670")]
    gateway_endpoint: String,

    /// Optional gateway TLS CA certificate path.
    #[arg(long)]
    gateway_tls_ca: Option<PathBuf>,

    /// Gateway TLS server name.
    #[arg(long, default_value = "localhost")]
    gateway_tls_server_name: String,

    /// Resource admission policy acknowledgement string.
    #[arg(long, default_value = DEFAULT_ADMISSION_POLICY_ACK)]
    resource_admission_policy: String,
}

#[tokio::main]
async fn main() -> ExitCode {
    if let Some(code) = serve::dispatch().await {
        return ExitCode::from(u8::try_from(code).unwrap_or(1));
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let args = StandaloneArgs::parse();
    if let Err(error) = run_standalone(args).await {
        tracing::error!(%error, "openshell-driver-seatbelt failed");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

async fn run_standalone(args: StandaloneArgs) -> Result<()> {
    let defaults = SeatbeltSettings::default();
    let state_dir = match args.state_dir {
        Some(dir) => dir,
        None => defaults.resolved_state_dir()?,
    };
    let sockets_dir = state_dir.join("sockets");
    std::fs::create_dir_all(&sockets_dir)
        .with_context(|| format!("create {}", sockets_dir.display()))?;
    let compute_socket = args
        .compute_socket
        .unwrap_or_else(|| sockets_dir.join("compute.sock"));
    let isolation_socket = args
        .isolation_socket
        .unwrap_or_else(|| sockets_dir.join("isolation.sock"));

    let tls_bundle = EphemeralTlsBundle::generate("openshell-seatbelt.local")?;
    let registry = BoundaryRegistry::new();
    let iso_backend = DeltaboxIsolationBackend::new(registry.clone());
    let compute_driver = DeltaboxComputeDriver::new(
        ComputeDriverConfig {
            driver_name: args.driver_name,
            state_dir,
            isolation_socket_path: isolation_socket.clone(),
            supervisor_bin: args
                .supervisor_bin
                .unwrap_or_else(|| defaults.resolved_supervisor_bin()),
            gateway_endpoint: args.gateway_endpoint,
            gateway_tls_ca: args.gateway_tls_ca,
            gateway_tls_server_name: Some(args.gateway_tls_server_name),
            isolation_tls_server_name: tls_bundle.server_name,
            isolation_tls_ca_pem: tls_bundle.ca_cert_pem,
            resource_admission_policy: args.resource_admission_policy,
        },
        registry,
    );

    info!("starting openshell-driver-seatbelt (standalone)");
    let iso_task = tokio::spawn(serve_tls_uds(
        isolation_socket,
        tls_bundle.server_config,
        iso_backend,
    ));
    let compute_task = tokio::spawn(serve_uds(compute_socket, compute_driver));
    let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .context("install SIGTERM handler")?;

    tokio::select! {
        res = iso_task => { res??; }
        res = compute_task => { res??; }
        _ = tokio::signal::ctrl_c() => {
            info!("received ctrl-c, shutting down");
        }
        _ = sigterm.recv() => {
            info!("received SIGTERM, shutting down");
        }
    }
    Ok(())
}
