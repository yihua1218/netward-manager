use crate::config::Config;
use anyhow::{anyhow, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::time::Instant;

#[derive(Clone)]
pub struct AiClient {
    client: Client,
    base_url: String,
    api_key: Option<String>,
    model_name: String,
    enabled: bool,
}

#[derive(Serialize)]
struct ChatMessage {
    role: String,
    content: String,
}

#[derive(Serialize)]
struct ChatRequest {
    model: String,
    messages: Vec<ChatMessage>,
}

#[derive(Deserialize)]
struct ChatResponse {
    choices: Vec<ChatChoice>,
    usage: Option<UsageInfo>,
}

#[derive(Deserialize)]
struct ChatChoice {
    message: ChatMessageResponse,
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct ChatMessageResponse {
    content: String,
}

#[derive(Deserialize)]
struct UsageInfo {
    total_tokens: Option<u32>,
}

pub struct ChatResult {
    pub content: String,
    pub total_tokens: u32,
    pub duration_ms: u64,
    pub finish_reason: Option<String>,
}

impl AiClient {
    pub fn new(config: &Config) -> Self {
        Self {
            client: Client::new(),
            base_url: config.ai_api_base_url.clone(),
            api_key: config.ai_api_key.clone(),
            model_name: config.ai_model_name.clone(),
            enabled: config.ai_enabled,
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub async fn chat(&self, system_prompt: &str, user_message: &str) -> Result<ChatResult> {
        if !self.enabled {
            return Err(anyhow!("AI backend is not enabled"));
        }

        let req_body = ChatRequest {
            model: self.model_name.clone(),
            messages: vec![
                ChatMessage {
                    role: "system".to_string(),
                    content: system_prompt.to_string(),
                },
                ChatMessage {
                    role: "user".to_string(),
                    content: user_message.to_string(),
                },
            ],
        };

        let url = format!("{}/chat/completions", self.base_url.trim_end_matches('/'));
        let mut request = self.client.post(url).json(&req_body);
        if let Some(api_key) = self.api_key.as_deref().filter(|key| !key.is_empty()) {
            request = request.bearer_auth(api_key);
        }

        let start = Instant::now();
        let response = request
            .send()
            .await?
            .error_for_status()?
            .json::<ChatResponse>()
            .await?;
        let duration_ms = start.elapsed().as_millis() as u64;
        let Some(choice) = response.choices.first() else {
            return Err(anyhow!("AI backend returned no choices"));
        };

        Ok(ChatResult {
            content: choice.message.content.clone(),
            total_tokens: response
                .usage
                .and_then(|usage| usage.total_tokens)
                .unwrap_or(0),
            duration_ms,
            finish_reason: choice.finish_reason.clone(),
        })
    }
}
