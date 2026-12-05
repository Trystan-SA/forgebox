//! Model Context Protocol client (stub: connecting is a no-op that logs).

use tracing::info;

/// Errors of the MCP client. Currently no operation can fail.
#[derive(Debug, thiserror::Error)]
pub enum Error {}

/// Connects to an MCP server and discovers its tools.
#[derive(Debug, Clone)]
pub struct Client {
    server_url: String,
}

impl Client {
    /// Creates a client for the given server URL.
    pub fn new(server_url: impl Into<String>) -> Self {
        Self {
            server_url: server_url.into(),
        }
    }

    /// Establishes a connection to the MCP server.
    pub async fn connect(&self) -> Result<(), Error> {
        info!(server = %self.server_url, "MCP client connecting");
        Ok(())
    }

    /// Disconnects from the MCP server.
    pub fn close(&self) -> Result<(), Error> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn connect_and_close_succeed() {
        let client = Client::new("http://localhost:1234");
        assert!(client.connect().await.is_ok());
        assert!(client.close().is_ok());
    }
}
