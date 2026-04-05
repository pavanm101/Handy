use crate::settings::{get_settings, write_settings, GITHUB_COPILOT_PROVIDER_ID};
use log::warn;
use reqwest::header::{ACCEPT, CONTENT_TYPE, USER_AGENT};
use serde::Deserialize;
use specta::Type;
use tauri::AppHandle;

const GITHUB_DEVICE_CODE_URL: &str = "https://github.com/login/device/code";
const GITHUB_ACCESS_TOKEN_URL: &str = "https://github.com/login/oauth/access_token";
const LEGACY_SHARED_GITHUB_COPILOT_CLIENT_ID: &str = "Ov23li8tweQw6odWQebz";
const HANDY_GITHUB_COPILOT_CLIENT_ID_ENV: &str = "HANDY_GITHUB_COPILOT_CLIENT_ID";
const FALLBACK_GITHUB_COPILOT_CLIENT_ID_ENV: &str = "GITHUB_COPILOT_CLIENT_ID";
const DEFAULT_POLL_INTERVAL_SECONDS: u64 = 5;
const GITHUB_DEVICE_FLOW_SCOPE: &str = "read:user";
const GITHUB_DEVICE_FLOW_GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:device_code";
const HANDY_USER_AGENT: &str = "Handy/1.0 (+https://github.com/cjpais/Handy)";
const JSON_MIME_TYPE: &str = "application/json";

#[derive(serde::Serialize, Type)]
pub struct GithubCopilotDeviceLoginStartResponse {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: Option<String>,
    pub expires_in: u64,
    pub interval_seconds: u64,
}

#[derive(serde::Serialize, Type)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum GithubCopilotDeviceLoginPollResponse {
    Pending {
        interval_seconds: u64,
    },
    SlowDown {
        interval_seconds: u64,
    },
    Success,
    Failed {
        error: String,
        error_description: Option<String>,
    },
}

#[derive(Debug, Deserialize)]
struct DeviceCodeApiResponse {
    device_code: String,
    user_code: String,
    verification_uri: String,
    verification_uri_complete: Option<String>,
    expires_in: u64,
    interval: u64,
}

#[derive(Debug, Deserialize)]
struct AccessTokenApiResponse {
    access_token: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
    interval: Option<u64>,
}

enum PollResolution {
    Pending {
        interval_seconds: u64,
    },
    SlowDown {
        interval_seconds: u64,
    },
    Success {
        access_token: String,
    },
    Failed {
        error: String,
        error_description: Option<String>,
    },
}

fn resolve_github_copilot_client_id() -> String {
    for env_key in [
        HANDY_GITHUB_COPILOT_CLIENT_ID_ENV,
        FALLBACK_GITHUB_COPILOT_CLIENT_ID_ENV,
    ] {
        if let Ok(value) = std::env::var(env_key) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }

    LEGACY_SHARED_GITHUB_COPILOT_CLIENT_ID.to_string()
}

fn uses_legacy_shared_copilot_client_id(client_id: &str) -> bool {
    client_id == LEGACY_SHARED_GITHUB_COPILOT_CLIENT_ID
}

fn resolve_poll_response(
    payload: AccessTokenApiResponse,
    current_interval_seconds: u64,
) -> PollResolution {
    if let Some(access_token) = payload.access_token {
        return PollResolution::Success { access_token };
    }

    match payload.error.as_deref() {
        Some("authorization_pending") => PollResolution::Pending {
            interval_seconds: payload.interval.unwrap_or(current_interval_seconds),
        },
        Some("slow_down") => {
            let fallback_interval = current_interval_seconds.saturating_add(5);
            PollResolution::SlowDown {
                interval_seconds: payload.interval.unwrap_or(fallback_interval),
            }
        }
        Some(error) => PollResolution::Failed {
            error: error.to_string(),
            error_description: payload.error_description,
        },
        None => PollResolution::Failed {
            error: "unknown_error".to_string(),
            error_description: payload
                .error_description
                .or_else(|| Some("No access token was returned by GitHub.".to_string())),
        },
    }
}

fn set_copilot_access_token(app: &AppHandle, access_token: String) {
    let mut settings = get_settings(app);
    settings
        .post_process_api_keys
        .insert(GITHUB_COPILOT_PROVIDER_ID.to_string(), access_token);
    write_settings(app, settings);
}

async fn post_json_to_github(
    url: &str,
    payload: serde_json::Value,
    error_context: &str,
) -> Result<reqwest::Response, String> {
    reqwest::Client::new()
        .post(url)
        .header(ACCEPT, JSON_MIME_TYPE)
        .header(CONTENT_TYPE, JSON_MIME_TYPE)
        .header(USER_AGENT, HANDY_USER_AGENT)
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("{}: {}", error_context, e))
}

#[tauri::command]
#[specta::specta]
pub async fn start_github_copilot_device_login(
) -> Result<GithubCopilotDeviceLoginStartResponse, String> {
    let client_id = resolve_github_copilot_client_id();
    if uses_legacy_shared_copilot_client_id(&client_id) {
        warn!(
            "Using shared GitHub Copilot OAuth client id. Browser authorization may show another app name. \
             Set HANDY_GITHUB_COPILOT_CLIENT_ID to your own GitHub OAuth app client id to show Handy branding."
        );
    }

    let response = post_json_to_github(
        GITHUB_DEVICE_CODE_URL,
        serde_json::json!({
            "client_id": client_id,
            "scope": GITHUB_DEVICE_FLOW_SCOPE
        }),
        "Failed to start Copilot device login",
    )
    .await?;

    let status = response.status();
    if !status.is_success() {
        let error_body = response
            .text()
            .await
            .unwrap_or_else(|_| "Failed to read GitHub error response".to_string());
        return Err(format!(
            "GitHub device login request failed ({}): {}",
            status, error_body
        ));
    }

    let payload: DeviceCodeApiResponse = response
        .json()
        .await
        .map_err(|e| format!("Failed to parse GitHub device login response: {}", e))?;

    Ok(GithubCopilotDeviceLoginStartResponse {
        device_code: payload.device_code,
        user_code: payload.user_code,
        verification_uri: payload.verification_uri,
        verification_uri_complete: payload.verification_uri_complete,
        expires_in: payload.expires_in,
        interval_seconds: payload.interval,
    })
}

#[tauri::command]
#[specta::specta]
pub async fn poll_github_copilot_device_login(
    app: AppHandle,
    device_code: String,
    current_interval_seconds: Option<u64>,
) -> Result<GithubCopilotDeviceLoginPollResponse, String> {
    let client_id = resolve_github_copilot_client_id();
    let poll_interval = current_interval_seconds.unwrap_or(DEFAULT_POLL_INTERVAL_SECONDS);

    let response = post_json_to_github(
        GITHUB_ACCESS_TOKEN_URL,
        serde_json::json!({
            "client_id": client_id,
            "device_code": device_code,
            "grant_type": GITHUB_DEVICE_FLOW_GRANT_TYPE
        }),
        "Failed to poll Copilot device login",
    )
    .await?;

    let status = response.status();
    let body_text = response
        .text()
        .await
        .map_err(|e| format!("Failed to read GitHub poll response: {}", e))?;

    let payload = serde_json::from_str::<AccessTokenApiResponse>(&body_text).map_err(|e| {
        format!(
            "Failed to parse GitHub poll response (status {}): {} (body: {})",
            status, e, body_text
        )
    })?;

    let resolved = resolve_poll_response(payload, poll_interval);

    Ok(match resolved {
        PollResolution::Pending { interval_seconds } => {
            GithubCopilotDeviceLoginPollResponse::Pending { interval_seconds }
        }
        PollResolution::SlowDown { interval_seconds } => {
            GithubCopilotDeviceLoginPollResponse::SlowDown { interval_seconds }
        }
        PollResolution::Success { access_token } => {
            set_copilot_access_token(&app, access_token);
            GithubCopilotDeviceLoginPollResponse::Success
        }
        PollResolution::Failed {
            error,
            error_description,
        } => GithubCopilotDeviceLoginPollResponse::Failed {
            error,
            error_description,
        },
    })
}

#[tauri::command]
#[specta::specta]
pub fn disconnect_github_copilot(app: AppHandle) -> Result<(), String> {
    set_copilot_access_token(&app, String::new());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{resolve_poll_response, AccessTokenApiResponse, PollResolution};

    #[test]
    fn resolves_pending_with_server_interval() {
        let payload = AccessTokenApiResponse {
            access_token: None,
            error: Some("authorization_pending".to_string()),
            error_description: None,
            interval: Some(9),
        };

        let resolved = resolve_poll_response(payload, 5);
        assert!(matches!(
            resolved,
            PollResolution::Pending {
                interval_seconds: 9
            }
        ));
    }

    #[test]
    fn resolves_slow_down_with_fallback_backoff() {
        let payload = AccessTokenApiResponse {
            access_token: None,
            error: Some("slow_down".to_string()),
            error_description: None,
            interval: None,
        };

        let resolved = resolve_poll_response(payload, 7);
        assert!(matches!(
            resolved,
            PollResolution::SlowDown {
                interval_seconds: 12
            }
        ));
    }

    #[test]
    fn resolves_success_when_access_token_exists() {
        let payload = AccessTokenApiResponse {
            access_token: Some("token-123".to_string()),
            error: None,
            error_description: None,
            interval: None,
        };

        let resolved = resolve_poll_response(payload, 5);
        assert!(matches!(resolved, PollResolution::Success { .. }));
    }

    #[test]
    fn resolves_failed_for_access_denied() {
        let payload = AccessTokenApiResponse {
            access_token: None,
            error: Some("access_denied".to_string()),
            error_description: Some("User denied access".to_string()),
            interval: None,
        };

        let resolved = resolve_poll_response(payload, 5);
        assert!(matches!(
            resolved,
            PollResolution::Failed {
                error,
                error_description: Some(_)
            } if error == "access_denied"
        ));
    }
}
