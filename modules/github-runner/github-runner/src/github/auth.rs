use std::{
    fmt, fs,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use anyhow::{Context, Result, bail};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use serde::{Deserialize, Serialize};
use ureq::Agent;

use crate::{clock::Clock, config::AuthConfig};

pub const HTTP_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
pub const HTTP_GLOBAL_TIMEOUT: Duration = Duration::from_secs(10);
const TOKEN_REFRESH_MARGIN_SECS: u64 = 300;
const FALLBACK_TOKEN_TTL_SECS: u64 = 3000;

#[derive(Clone, PartialEq, Eq)]
pub struct SecretString(String);

impl SecretString {
    #[must_use]
    pub fn new(value: String) -> Self {
        Self(value)
    }

    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

impl fmt::Display for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

#[must_use]
pub fn redact_secrets(text: &str, secrets: &[&str]) -> String {
    let mut sanitized = text.to_owned();
    for secret in secrets {
        if !secret.is_empty() {
            sanitized = sanitized.replace(secret, "<redacted>");
        }
    }
    sanitized
}

#[derive(Debug)]
pub struct AbortedError;

impl fmt::Display for AbortedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("aborted by shutdown signal")
    }
}

impl std::error::Error for AbortedError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenExchangeStatusError {
    pub status: u16,
}

impl fmt::Display for TokenExchangeStatusError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "GitHub App token exchange returned HTTP {}", self.status)
    }
}

impl std::error::Error for TokenExchangeStatusError {}

#[must_use]
pub fn build_http_agent() -> Agent {
    Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(HTTP_CONNECT_TIMEOUT))
        .timeout_global(Some(HTTP_GLOBAL_TIMEOUT))
        .build()
        .into()
}

#[derive(Serialize)]
struct AppJwtClaims {
    iat: u64,
    exp: u64,
    iss: String,
}

#[derive(Deserialize)]
struct InstallationTokenResponse {
    token: String,
    #[serde(default)]
    expires_at: Option<String>,
}

enum AuthMaterial {
    Pat(SecretString),
    AppJwt {
        app_id: u64,
        encoding_key: EncodingKey,
    },
    GitHubApp {
        app_id: u64,
        installation_id: u64,
        encoding_key: EncodingKey,
        cached_token: Option<CachedToken>,
    },
}

struct CachedToken {
    token: SecretString,
    expires_unix_secs: u64,
}

pub struct GitHubAuth {
    api_base: String,
    agent: Agent,
    material: AuthMaterial,
}

impl GitHubAuth {
    pub fn from_credentials_dir(
        auth: &AuthConfig,
        credentials_dir: &Path,
        api_base: &str,
    ) -> Result<Self> {
        let cred_path = credentials_dir.join(auth.credential_name());
        let bytes = fs::read(&cred_path)
            .with_context(|| format!("failed to read credential file {}", cred_path.display()))?;
        Self::from_bytes(auth, &bytes, api_base)
    }

    pub fn from_bytes(auth: &AuthConfig, raw: &[u8], api_base: &str) -> Result<Self> {
        let material = match auth {
            AuthConfig::Pat { .. } => {
                let text = std::str::from_utf8(raw)
                    .context("PAT credential is not valid UTF-8")?
                    .trim();
                if text.is_empty() {
                    bail!("PAT credential file is empty");
                }
                AuthMaterial::Pat(SecretString::new(text.to_owned()))
            }
            AuthConfig::GithubApp {
                app_id,
                installation_id,
                ..
            } => {
                let encoding_key = EncodingKey::from_rsa_pem(raw)
                    .context("failed to parse GitHub App RSA private key PEM")?;
                AuthMaterial::GitHubApp {
                    app_id: *app_id,
                    installation_id: *installation_id,
                    encoding_key,
                    cached_token: None,
                }
            }
        };
        Ok(Self {
            api_base: api_base.trim_end_matches('/').to_owned(),
            agent: build_http_agent(),
            material,
        })
    }

    pub fn from_app_jwt(app_id: u64, pem: &[u8], api_base: &str) -> Result<Self> {
        let encoding_key = EncodingKey::from_rsa_pem(pem)
            .context("failed to parse GitHub App RSA private key PEM")?;
        Ok(Self {
            api_base: api_base.trim_end_matches('/').to_owned(),
            agent: build_http_agent(),
            material: AuthMaterial::AppJwt {
                app_id,
                encoding_key,
            },
        })
    }

    pub fn bearer_token(&mut self, clock: &dyn Clock, abort: &AtomicBool) -> Result<SecretString> {
        if abort.load(Ordering::Acquire) {
            return Err(AbortedError.into());
        }
        match &mut self.material {
            AuthMaterial::Pat(token) => Ok(token.clone()),
            AuthMaterial::AppJwt {
                app_id,
                encoding_key,
            } => mint_app_jwt(*app_id, encoding_key, clock.wall_unix_secs()),
            AuthMaterial::GitHubApp {
                app_id,
                installation_id,
                encoding_key,
                cached_token,
            } => {
                let now = clock.wall_unix_secs();
                if let Some(cached) = cached_token
                    && now.saturating_add(TOKEN_REFRESH_MARGIN_SECS) < cached.expires_unix_secs
                {
                    return Ok(cached.token.clone());
                }
                let jwt = mint_app_jwt(*app_id, encoding_key, now)?;
                let url = format!(
                    "{}/app/installations/{installation_id}/access_tokens",
                    self.api_base
                );
                let mut response = self
                    .agent
                    .post(&url)
                    .header("Accept", "application/vnd.github+json")
                    .header("X-GitHub-Api-Version", "2022-11-28")
                    .header("User-Agent", "aegis-github-runner")
                    .header("Authorization", &format!("Bearer {}", jwt.expose()))
                    .send_empty()
                    .map_err(|err| {
                        let clean = redact_secrets(&err.to_string(), &[jwt.expose()]);
                        anyhow::anyhow!("GitHub App token exchange failed: {clean}")
                    })?;
                let status = response.status().as_u16();
                if !(200..300).contains(&status) {
                    return Err(TokenExchangeStatusError { status }.into());
                }
                let body = response
                    .body_mut()
                    .read_to_string()
                    .context("failed to read GitHub App token response body")?;
                let parsed: InstallationTokenResponse = serde_json::from_str(&body)
                    .context("failed to parse GitHub App installation token response")?;
                if parsed.token.is_empty() {
                    bail!("GitHub App token exchange returned an empty token");
                }
                let expires_unix_secs = parsed
                    .expires_at
                    .as_deref()
                    .and_then(parse_rfc3339_utc_secs)
                    .unwrap_or_else(|| now.saturating_add(FALLBACK_TOKEN_TTL_SECS));
                let token = SecretString::new(parsed.token);
                *cached_token = Some(CachedToken {
                    token: token.clone(),
                    expires_unix_secs,
                });
                Ok(token)
            }
        }
    }

    pub fn invalidate_cached_token(&mut self) -> bool {
        if let AuthMaterial::GitHubApp { cached_token, .. } = &mut self.material {
            *cached_token = None;
            return true;
        }
        false
    }
}

pub fn mint_app_jwt(
    app_id: u64,
    encoding_key: &EncodingKey,
    now_unix_secs: u64,
) -> Result<SecretString> {
    let claims = AppJwtClaims {
        iat: now_unix_secs.saturating_sub(60),
        exp: now_unix_secs.saturating_add(540),
        iss: app_id.to_string(),
    };
    let encoded = encode(&Header::new(Algorithm::RS256), &claims, encoding_key)
        .context("failed to sign GitHub App RS256 JWT")?;
    Ok(SecretString::new(encoded))
}

#[must_use]
pub fn parse_rfc3339_utc_secs(input: &str) -> Option<u64> {
    let trimmed = input.trim().strip_suffix('Z')?;
    let (date_part, time_part) = trimmed.split_once('T')?;
    let mut date_iter = date_part.split('-');
    let year: i64 = date_iter.next()?.parse().ok()?;
    let month: u32 = date_iter.next()?.parse().ok()?;
    let day: u32 = date_iter.next()?.parse().ok()?;
    if date_iter.next().is_some()
        || !(1970..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
    {
        return None;
    }
    let time_core = time_part.split('.').next()?;
    let mut time_iter = time_core.split(':');
    let hour: u64 = time_iter.next()?.parse().ok()?;
    let minute: u64 = time_iter.next()?.parse().ok()?;
    let second: u64 = time_iter.next()?.parse().ok()?;
    if time_iter.next().is_some() || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let days = days_from_civil(year, month, day);
    if days < 0 {
        return None;
    }
    let day_secs = u64::try_from(days).ok()?.checked_mul(86_400)?;
    day_secs.checked_add(hour * 3600 + minute * 60 + second)
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let d = i64::from(day);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}
