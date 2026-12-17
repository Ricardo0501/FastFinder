//! Synchronous Named Pipe / Unix Socket client for querying `ServiceHost`.

use crate::protocol::{read_frame, write_frame, ServiceRequest, ServiceResponse, ServiceStatus};
use crate::transport::{connect, IpcStream};
use ff_core::{FfError, FfResult};
use ff_search::{SearchOptions, SearchResponse};

/// Connected IPC client for FastFinder's background indexing service.
pub struct ServiceClient {
    stream: IpcStream,
}

impl ServiceClient {
    /// Connects to a running `ServiceHost` at `endpoint`.
    pub fn connect(endpoint: &str) -> FfResult<Self> {
        let stream = connect(endpoint)?;
        Ok(Self { stream })
    }

    /// Sends a health-check ping.
    pub fn ping(&mut self) -> FfResult<()> {
        write_frame(&mut self.stream, &ServiceRequest::Ping)?;
        match read_frame::<ServiceResponse, _>(&mut self.stream)? {
            ServiceResponse::Pong => Ok(()),
            ServiceResponse::Error(msg) => Err(FfError::Platform(msg)),
            other => Err(FfError::Platform(format!(
                "unexpected ping response: {other:?}"
            ))),
        }
    }

    /// Fetches live index metrics and delta counters.
    pub fn status(&mut self) -> FfResult<ServiceStatus> {
        write_frame(&mut self.stream, &ServiceRequest::Status)?;
        match read_frame::<ServiceResponse, _>(&mut self.stream)? {
            ServiceResponse::Status(s) => Ok(s),
            ServiceResponse::Error(msg) => Err(FfError::Platform(msg)),
            other => Err(FfError::Platform(format!(
                "unexpected status response: {other:?}"
            ))),
        }
    }

    /// Executes a query remotely over IPC.
    pub fn search(
        &mut self,
        query: &str,
        opts: SearchOptions,
        generation: u64,
    ) -> FfResult<SearchResponse> {
        write_frame(
            &mut self.stream,
            &ServiceRequest::Search {
                query: query.to_string(),
                opts,
                generation,
            },
        )?;
        match read_frame::<ServiceResponse, _>(&mut self.stream)? {
            ServiceResponse::Search(r) => Ok(r),
            ServiceResponse::Error(msg) => Err(FfError::Platform(msg)),
            other => Err(FfError::Platform(format!(
                "unexpected search response: {other:?}"
            ))),
        }
    }

    /// Requests a graceful shutdown (saving snapshot if configured).
    pub fn shutdown(&mut self) -> FfResult<()> {
        write_frame(&mut self.stream, &ServiceRequest::Shutdown)?;
        match read_frame::<ServiceResponse, _>(&mut self.stream)? {
            ServiceResponse::Ack => Ok(()),
            ServiceResponse::Error(msg) => Err(FfError::Platform(msg)),
            other => Err(FfError::Platform(format!(
                "unexpected shutdown response: {other:?}"
            ))),
        }
    }
}
