//! API Response model

use serde::{Deserialize, Serialize};

/// HTTP Response from a request
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ApiResponse {
    #[serde(default)]
    pub skipped: bool,
    pub status: u16,
    pub status_text: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub size: usize,
    pub time_ms: u128,
    pub error: Option<String>,
    #[serde(default, skip_serializing)]
    pub raw_body: Vec<u8>,
    #[serde(default)]
    pub headers_time_ms: u128,
    #[serde(default)]
    pub tests: Vec<super::TestResult>,
}

impl ApiResponse {
    pub fn error(msg: impl Into<String>) -> Self {
        Self {
            error: Some(msg.into()),
            ..Default::default()
        }
    }

    pub fn is_success(&self) -> bool {
        self.error.is_none() && (200..300).contains(&self.status)
    }
}
