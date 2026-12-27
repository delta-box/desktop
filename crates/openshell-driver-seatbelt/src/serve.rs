// SPDX-License-Identifier: Apache-2.0

//! Launched-driver commands (`serve` and `preflight`) implementing `OpenShell`'s
//! `DriverLaunch` protocol (`openshell-driver-sdk`).

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use clap::Parser;
use openshell_core::VERSION;
use openshell_core::proto::compute::v1::compute_driver_server::ComputeDriverServer;
use openshell_driver_sdk::launch::{ConfigureRequest, Deferred, Launch, LaunchInfo};
use openshell_driver_sdk::{GatewayContext, StartResult};
use openshell_driver_seatbelt::auth::EphemeralTlsBundle;
use openshell_driver_seatbelt::compute_driver::{ComputeDriverConfig, DeltaboxComputeDriver};
use openshell_driver_seatbelt::isolation_backend::{
    BoundaryRegistry, DeltaboxIsolationBackend, serve_tls_uds,
};
use openshell_driver_seatbelt::settings::SeatbeltSettings;
use tokio::net::UnixListener;
use tokio_stream::wrappers::UnixListenerStream;
use tonic::Status;
use tracing::info;

#[derive(Parser, Debug)]
#[command(name = "openshell-driver-seatbelt serve")]
struct ServeArgs {
    #[arg(long)]
    bind_socket: PathBuf,

    #[arg(long)]
    expected_peer_pid: u32,

    #[arg(long, default_value = "info")]
    log_level: String,
}

/// Dispatch `serve` or `preflight` when passed as the first argument.
pub async fn dispatch() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1)?.as_str() {
        "serve" => {
            let parsed = ServeArgs::parse_from(
                std::iter::once("openshell-driver-seatbelt serve".to_string())
                    .chain(args.into_iter().skip(2)),
            );
            Some(serve(parsed).await)
        }
        "preflight" => Some(preflight()),
        _ => None,
    }
}

fn read_settings() -> Result<SeatbeltSettings, StartResult> {
    let raw = openshell_driver_sdk::read_stdin_table()
        .map_err(|error| StartResult::invalid_config(format!("read driver table: {error}")))?;
    let table: toml::Table = raw
        .parse()
        .map_err(|error| StartResult::invalid_config(format!("parse driver table: {error}")))?;
    SeatbeltSettings::from_table(&table)
        .map_err(|error| StartResult::invalid_config(error.to_string()))
}

fn preflight() -> i32 {
    match read_settings() {
        Ok(_) => 0,
        Err(result) => result.report(),
    }
}

async fn serve(args: ServeArgs) -> i32 {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(args.log_level.clone()));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();

    match run(args).await {
        Ok(()) => 0,
        Err(result) => result.report(),
    }
}

async fn run(args: ServeArgs) -> Result<(), StartResult> {
    let settings = read_settings()?;

    if let Some(parent) = args.bind_socket.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| StartResult::error(format!("create socket dir: {error}")))?;
    }
    let _ = std::fs::remove_file(&args.bind_socket);
    let listener = UnixListener::bind(&args.bind_socket)
        .map_err(|error| StartResult::error(format!("bind socket: {error}")))?;
    std::fs::set_permissions(&args.bind_socket, std::fs::Permissions::from_mode(0o600))
        .map_err(|error| StartResult::error(format!("chmod socket: {error}")))?;

    let launch = Launch::new(
        LaunchInfo {
            driver_name: "seatbelt".to_string(),
            driver_version: VERSION.to_string(),
            features: Vec::new(),
        },
        move |request| {
            let settings = settings.clone();
            async move { apply_configure(settings, request) }
        },
    );
    let shutdown = launch.shutdown();
    let configured = launch.configured();
    let deferred = Deferred::new(configured, |driver: &DeltaboxComputeDriver| {
        ComputeDriverServer::new(driver.clone())
    });

    info!(
        socket = %args.bind_socket.display(),
        expected_peer_pid = args.expected_peer_pid,
        "Starting macOS Seatbelt compute driver"
    );

    let result = tonic::transport::Server::builder()
        .layer(openshell_otel::compute_driver_rpc_layer())
        .add_service(launch.into_server())
        .add_service(deferred)
        .serve_with_incoming_shutdown(
            UnixListenerStream::new(listener),
            openshell_driver_sdk::stop_when_released(
                shutdown,
                shutdown_signal(),
                openshell_driver_sdk::EXTERNAL_STOP_GRACE,
            ),
        )
        .await;
    let _ = std::fs::remove_file(&args.bind_socket);
    result.map_err(|error| StartResult::error(format!("serve: {error}")))
}

fn apply_configure(
    settings: SeatbeltSettings,
    request: ConfigureRequest,
) -> Result<DeltaboxComputeDriver, Status> {
    let gateway = GatewayContext::try_from(&request.gateway.clone().unwrap_or_default())?;
    let tls_enabled = gateway.tls_ca_path.is_some();
    let gateway_endpoint = if settings.grpc_endpoint.trim().is_empty() {
        let port = gateway.gateway_port.ok_or_else(|| {
            Status::invalid_argument("grpc_endpoint is required when the gateway supplies no port")
        })?;
        let scheme = if tls_enabled { "https" } else { "http" };
        format!("{scheme}://127.0.0.1:{port}")
    } else {
        settings.grpc_endpoint.clone()
    };
    if openshell_driver_sdk::endpoint_uses_tls(&gateway_endpoint) && !tls_enabled {
        return Err(Status::invalid_argument(
            "grpc_endpoint uses https:// but the gateway supplied no CA path",
        ));
    }

    let admission =
        openshell_driver_sdk::admission_from_json(&request.resource_admission_policy_json)?;
    let admission_policy = admission.acknowledgement();

    let state_dir = settings
        .resolved_state_dir()
        .map_err(|error| Status::internal(format!("resolve state_dir: {error}")))?;
    let sockets_dir = state_dir.join("sockets");
    std::fs::create_dir_all(&sockets_dir)
        .map_err(|error| Status::internal(format!("create sockets dir: {error}")))?;
    let isolation_socket = sockets_dir.join("isolation.sock");

    let tls_bundle = EphemeralTlsBundle::generate("openshell-seatbelt.local")
        .map_err(|error| Status::internal(format!("generate ephemeral TLS bundle: {error}")))?;
    let registry = BoundaryRegistry::new();
    let iso_backend = DeltaboxIsolationBackend::new(registry.clone());

    let iso_socket_bg = isolation_socket.clone();
    let iso_tls = tls_bundle.server_config;
    tokio::spawn(async move {
        if let Err(error) = serve_tls_uds(iso_socket_bg, iso_tls, iso_backend).await {
            tracing::error!(%error, "Seatbelt isolation backend exited unexpectedly");
        }
    });

    Ok(DeltaboxComputeDriver::new(
        ComputeDriverConfig {
            driver_name: "seatbelt".to_string(),
            state_dir,
            isolation_socket_path: isolation_socket,
            supervisor_bin: settings.resolved_supervisor_bin(),
            gateway_endpoint,
            gateway_tls_ca: gateway.tls_ca_path,
            gateway_tls_server_name: Some("localhost".to_string()),
            isolation_tls_server_name: tls_bundle.server_name,
            isolation_tls_ca_pem: tls_bundle.ca_cert_pem,
            resource_admission_policy: admission_policy,
        },
        registry,
    ))
}

async fn shutdown_signal() {
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("install SIGTERM handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = terminate.recv() => {}
    }
    info!("Shutdown signal received; stopping Seatbelt compute driver");
}
