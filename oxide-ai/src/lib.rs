//! Oxide AI — NVIDIA API client, Agent, and Project AI

pub mod client;
pub mod agent;
pub mod project;

pub use client::{NvidiaClient, ChatRequest, ChatResponse, ChatChunk};
pub use agent::{Agent, AgentConfig, AgentStep, AgentAction, AgentPermissions, PermissionLevel, ScrollDirection, ScreenshotArea};
pub use project::ProjectAI;

use oxide_core::{OxideResult, types::*};
use std::sync::Arc;
use tokio::sync::RwLock;

/// AI subsystem manager
pub struct AiManager {
    nvidia_client: Arc<NvidiaClient>,
    agent: Arc<Agent>,
    project_ai: Arc<ProjectAI>,
    config: Arc<RwLock<AiConfig>>,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct AiConfig {
    pub enabled: bool,
    pub endpoint: String,
    pub model: String,
    pub api_key_keychain_entry: String,
    pub system_prompt: String,
    pub send_page_context: bool,
    pub temperature: f32,
    pub max_tokens: u32,
    pub quick_actions: Vec<QuickAction>,
    pub agent_permissions: AgentPermissions,
    pub project_ai_enabled: bool,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct QuickAction {
    pub id: String,
    pub name: String,
    pub prompt: String,
    pub icon: String,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            endpoint: "https://integrate.api.nvidia.com/v1".into(),
            model: "meta/llama-3.3-70b-instruct".into(),
            api_key_keychain_entry: "oxide.ai.api_key".into(),
            system_prompt: "You are a helpful AI assistant integrated into the Oxide browser. You have access to the current page content when the user enables it. Be concise and helpful.".into(),
            send_page_context: false,
            temperature: 0.7,
            max_tokens: 4096,
            quick_actions: vec![
                QuickAction { id: "summarize".into(), name: "Summarize Page".into(), prompt: "Summarize the current page in 3-5 bullet points.".into(), icon: "file-text".into() },
                QuickAction { id: "explain".into(), name: "Explain Selection".into(), prompt: "Explain the selected text in simple terms.".into(), icon: "lightbulb".into() },
                QuickAction { id: "translate".into(), name: "Translate".into(), prompt: "Translate the selected text or page to English.".into(), icon: "globe".into() },
            ],
            agent_permissions: AgentPermissions::default(),
            project_ai_enabled: true,
        }
    }
}

impl AiManager {
    pub async fn new(config: AiConfig) -> OxideResult<Self> {
        let nvidia_client = Arc::new(NvidiaClient::new(&config)?);
        let agent = Arc::new(Agent::new(config.agent_permissions.clone()));
        let project_ai = Arc::new(ProjectAI::new(nvidia_client.clone()));
        
        Ok(Self {
            nvidia_client,
            agent,
            project_ai,
            config: Arc::new(RwLock::new(config)),
        })
    }
    
    pub async fn chat(&self, request: ChatRequest) -> OxideResult<ChatResponse> {
        let config = self.config.read().await;
        if !config.enabled {
            return Err(oxide_core::OxideError::Ai("AI is disabled".into()));
        }
        
        self.nvidia_client.chat(request).await
    }
    
    pub async fn run_agent(&self, goal: String, tab_ids: Vec<Ulid>) -> OxideResult<String> {
        self.agent.run(goal, tab_ids).await
    }
    
    pub async fn query_project(&self, project_id: Ulid, question: String) -> OxideResult<String> {
        self.project_ai.query(project_id, question).await
    }
}