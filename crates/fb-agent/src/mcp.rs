use tracing::info;

#[derive(Debug, thiserror::Error)]
pub enum Error {}

#[derive(Debug, Clone)]
pub struct Client {
    server_url: String,
}

impl Client {
    pub fn new(server_url: impl Into<String>) -> Self {
        Self {
            server_url: server_url.into(),
        }
    }

    pub async fn connect(&self) -> Result<(), Error> {
        info!(server = %self.server_url, "MCP client connecting");
        Ok(())
    }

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
