// SPDX-License-Identifier: Apache-2.0

//! macOS host-native Seatbelt (`sandbox-exec`) compute driver and isolation
//! backend for `OpenShell`.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

pub mod auth;
pub mod compute_driver;
pub mod identity;
pub mod isolation_backend;
pub mod net_proxy;
pub mod proto;
pub mod pty;
pub mod seatbelt;
pub mod settings;
pub mod sftp;
