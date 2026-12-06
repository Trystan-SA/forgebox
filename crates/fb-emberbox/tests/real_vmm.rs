#![cfg(feature = "firecracker-integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::time::Duration;

use fb_emberbox::{AllocRequest, Backend, FirecrackerBackend, FirecrackerConfig};
use serde_json::json;

fn variable(name: &str) -> PathBuf {
    PathBuf::from(
        std::env::var(name).unwrap_or_else(|_| panic!("{name} must name a file for this test")),
    )
}

#[tokio::test]
async fn a_real_microvm_boots_and_runs_a_tool_call() {
    let backend = FirecrackerBackend::new(FirecrackerConfig {
        firecracker_binary: variable("EMBERBOX_FIRECRACKER_BIN"),
        kernel_path: Some(variable("EMBERBOX_FIRECRACKER_KERNEL")),
        rootfs_path: Some(variable("EMBERBOX_FIRECRACKER_ROOTFS")),
        boot_timeout: Duration::from_secs(45),
        ..FirecrackerConfig::default()
    });
    let handle = backend.boot(&AllocRequest::default()).await.unwrap();
    let result = backend
        .exec(
            &handle,
            "bash",
            &json!({"command": "echo hi"}),
            Some(Duration::from_secs(30)),
        )
        .await;
    backend.destroy(&handle).await.unwrap();
    let result = result.unwrap();
    assert!(!result.is_error, "{result:?}");
    assert_eq!(result.content, "hi\n");
}
