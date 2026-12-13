//! NVIDIA API Client for chat completions

use oxide_core::{OxideError, OxideResult, types::*};
use reqwest::{Client, header::{HeaderMap, HeaderValue, AUTHORIZATION, CONTENT_TYPE}};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::RwLock;
use keyring::Entry;
use url::Url;

/// NVIDIA API client for chat completions
pub struct NvidiaClient {
    http_client: Client,
    base_url: Url,
    model: String,
    api_key_entry: String,
    api_key: Arc<RwLock<Option<String>>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatRequest {
    pub messages: Vec<ChatMessage>,
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_context: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChatResponse {
    pub id: String,
    pub object: String,
    pub created: u64,
    pub model: String,
    pub choices: Vec<ChatChoice>,
    pub usage: Option<Usage>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChatChoice {
    pub index: u32,
    pub message: ChatMessage,
    pub finish_reason: Option<String>,
    #[serde(rename = "delta")]
    pub delta_message: Option<ChatMessage>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Usage {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub total_tokens: u32,
}

/// Streaming chunk
#[derive(Debug, Clone, Deserialize)]
pub struct ChatChunk {
    pub id: String,
    pub object: String,
    pub created: u64,
    pub model: String,
    pub choices: Vec<ChunkChoice>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChunkChoice {
    pub index: u32,
    pub delta: ChatMessage,
    pub finish_reason: Option<String>,
}

impl NvidiaClient {
    pub fn new(config: &crate::AiConfig) -> OxideResult<Self> {
        let base_url = Url::parse(&config.endpoint)
            .map_err(|e| OxideError::Ai(format!("Invalid endpoint URL: {}", e)))?;
        
        let http_client = Client::builder()
            .timeout(std::time::Duration::from_secs(120))
            .build()
            .map_err(|e| OxideError::Ai(format!("Failed to create HTTP client: {}", e)))?;
        
        Ok(Self {
            http_client,
            base_url,
            model: config.model.clone(),
            api_key_entry: config.api_key_keychain_entry.clone(),
            api_key: Arc::new(RwLock::new(None)),
        })
    }
    
    /// Load API key from OS keychain
    async fn get_api_key(&self) -> OxideResult<String> {
        // Check cache first
        if let Some(key) = self.api_key.read().await.as_ref() {
            return Ok(key.clone());
        }
        
        // Load from keychain
        let entry = Entry::new("Oxide", &self.api_key_entry)
            .map_err(|e| OxideError::Ai(format!("Keyring error: {}", e)))?;
        
        let password = entry.get_password()
            .map_err(|e| OxideError::Ai(format!("Failed to get API key from keychain: {}", e)))?;
        
        // Cache it
        self.api_key.write().await.replace(password.clone());
        
        Ok(password)
    }
    
    /// Save API key to OS keychain
    pub async fn set_api_key(&self, key: String) -> OxideResult<()> {
        let entry = Entry::new("Oxide", &self.api_key_entry)
            .map_err(|e| OxideError::Ai(format!("Keyring error: {}", e)))?;
        
        entry.set_password(&key)
            .map_err(|e| OxideError::Ai(format!("Failed to save API key to keychain: {}", e)))?;
        
        self.api_key.write().await.replace(key);
        
        Ok(())
    }
    
    /// Send a chat completion request
    pub async fn chat(&self, mut request: ChatRequest) -> OxideResult<ChatResponse> {
        let api_key = self.get_api_key().await?;
        
        // Use default model if not specified
        if request.model.is_empty() {
            request.model = self.model.clone();
        }
        
        // Prepare messages
        let mut messages = Vec::new();
        
        // Add system prompt if provided
        if let Some(system) = request.system_prompt {
            messages.push(ChatMessage { role: ChatRole::System, content: system });
        }
        
        // Add page context if provided
        if let Some(context) = request.page_context {
            messages.push(ChatMessage { 
                role: ChatRole::System, 
                content: format!("Page context:\n{}", context) 
            });
        }
        
        // Add user messages
        messages.extend(request.messages);
        
        let body = serde_json::json!({
            "model": request.model,
            "messages": messages,
            "temperature": request.temperature.unwrap_or(0.7),
            "max_tokens": request.max_tokens.unwrap_or(4096),
            "stream": request.stream.unwrap_or(false),
        });
        
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        headers.insert(AUTHORIZATION, HeaderValue::from_str(&format!("Bearer {}", api_key))
            .map_err(|e| OxideError::Ai(format!("Invalid auth header: {}", e)))?);
        
        let url = self.base_url.join("chat/completions")
            .map_err(|e| OxideError::Ai(format!("Invalid URL: {}", e)))?;
        
        let response = self.http_client
            .post(url)
            .headers(headers)
            .json(&body)
            .send()
            .await
            .map_err(|e| OxideError::Ai(format!("Request failed: {}", e)))?;
        
        if !response.status().is_success() {
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            return Err(OxideError::Ai(format!("API error {}: {}", status, text)));
        }
        
        let chat_response: ChatResponse = response.json().await
            .map_err(|e| OxideError::Ai(format!("Failed to parse response: {}", e)))?;
        
        Ok(chat_response)
    }
    
    /// Send a streaming chat completion request
    pub async fn chat_stream(&self, mut request: ChatRequest) -> OxideResult<reqwest::Response> {
        let api_key = self.get_api_key().await?;
        
        if request.model.is_empty() {
            request.model = self.model.clone();
        }
        
        request.stream = Some(true);
        
        let mut messages = Vec::new();
        
        if let Some(system) = request.system_prompt {
            messages.push(ChatMessage { role: ChatRole::System, content: system });
        }
        
        if let Some(context) = request.page_context {
            messages.push(ChatMessage { 
                role: ChatRole::System, 
                content: format!("Page context:\n{}", context) 
            });
        }
        
        messages.extend(request.messages);
        
        let body = serde_json::json!({
            "model": request.model,
            "messages": messages,
            "temperature": request.temperature.unwrap_or(0.7),
            "max_tokens": request.max_tokens.unwrap_or(4096),
            "stream": true,
        });
        
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        headers.insert(AUTHORIZATION, HeaderValue::from_str(&format!("Bearer {}", api_key))
            .map_err(|e| OxideError::Ai(format!("Invalid auth header: {}", e)))?);
        
        let url = self.base_url.join("chat/completions")
            .map_err(|e| OxideError::Ai(format!("Invalid URL: {}", e)))?;
        
        let response = self.http_client
            .post(url)
            .headers(headers)
            .json(&body)
            .send()
            .await
            .map_err(|e| OxideError::Ai(format!("Request failed: {}", e)))?;
        
        if !response.status().is_success() {
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            return Err(OxideError::Ai(format!("API error {}: {}", status, text)));
        }
        
        Ok(response)
    }
}