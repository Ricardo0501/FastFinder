//! Lightweight FastFinder background indexing service and IPC client/server
//! using Windows Named Pipes or Unix Domain Sockets.

pub mod client;
pub mod protocol;
pub mod server;
pub mod transport;

pub use client::ServiceClient;
pub use protocol::{ServiceRequest, ServiceResponse, ServiceStatus};
pub use server::ServiceHost;
pub use transport::DEFAULT_ENDPOINT;
