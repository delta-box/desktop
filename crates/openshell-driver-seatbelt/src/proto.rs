// SPDX-License-Identifier: Apache-2.0

//! Re-exports of `openshell-core` protobuf definitions so the Seatbelt driver
//! shares wire types directly with the gateway without vendored `.proto` files.

pub mod openshell {
    pub mod compute {
        pub use openshell_core::proto::compute::v1;
    }
    pub mod extension {
        pub use openshell_core::proto::extension::v1;
    }
    pub mod sandbox {
        pub use openshell_core::proto::sandbox::v1;
        pub mod backend {
            pub use openshell_core::proto::sandbox::backend::v1;
        }
        pub mod protocol {
            pub use openshell_core::proto::sandbox::protocol::v1;
        }
    }
}
