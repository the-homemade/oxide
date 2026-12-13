//! Project AI — Context-aware AI for specific projects

use oxide_core::{OxideError, OxideResult, types::*};
use crate::client::NvidiaClient;
use std::sync::Arc;
use std::collections::HashMap;
use tokio::sync::RwLock;
use serde::{Deserialize, Serialize};

/// Project-scoped AI assistant
pub struct ProjectAI {
    nvidia_client: Arc<NvidiaClient>,
    project_contexts: Arc<RwLock<HashMap<Ulid, ProjectContext>>>,
}

/// Context for a project
#[derive(Debug, Clone, Serialize, Deserialize)]
struct ProjectContext {
    project_id: Ulid,
    tab_contents: HashMap<Ulid, TabContent>,
    notes: Vec<Note>,
    last_updated: chrono::DateTime<chrono::Utc>,
}

/// Cached tab content
#[derive(Debug, Clone, Serialize, Deserialize)]
struct TabContent {
    tab_id: Ulid,
    url: String,
    title: String,
    text: String,
    extracted_at: chrono::DateTime<chrono::Utc>,
}

/// Note in a project
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Note {
    id: Ulid,
    title: String,
    content: String,
    tags: Vec<String>,
    created_at: chrono::DateTime<chrono::Utc>,
    updated_at: chrono::DateTime<chrono::Utc>,
}

impl ProjectAI {
    pub fn new(nvidia_client: Arc<NvidiaClient>) -> Self {
        Self {
            nvidia_client,
            project_contexts: Arc::new(RwLock::new(HashMap::new())),
        }
    }
    
    /// Query the project AI
    pub async fn query(&self, project_id: Ulid, question: String) -> OxideResult<String> {
        // Get or create project context
        let context = self.get_or_create_context(project_id).await?;
        
        // Build context from tabs and notes
        let context_text = self.build_context(&context).await?;
        
        // Send to AI with project context
        let request = crate::client::ChatRequest {
            messages: vec![
                crate::client::ChatMessage {
                    role: crate::client::ChatRole::System,
                    content: format!("You are an AI assistant for a specific project. Use only the provided project context (tabs and notes) to answer questions. If the answer is not in the context, say so.\n\nProject Context:\n{}", context_text),
                },
                crate::client::ChatMessage {
                    role: crate::client::ChatRole::User,
                    content: question,
                },
            ],
            model: "meta/llama-3.3-70b-instruct".into(),
            temperature: Some(0.3),
            max_tokens: Some(2048),
            stream: Some(false),
            system_prompt: None,
            page_context: None,
        };
        
        let response = self.nvidia_client.chat(request).await?;
        
        Ok(response.choices.first()
            .map(|c| c.message.content.clone())
            .unwrap_or_else(|| "No response".into()))
    }
    
    /// Update project context with tab content
    pub async fn update_tab_content(&self, project_id: Ulid, tab_id: Ulid, url: String, title: String, text: String) -> OxideResult<()> {
        let mut contexts = self.project_contexts.write().await;
        let context = contexts.entry(project_id).or_insert_with(|| ProjectContext {
            project_id,
            tab_contents: HashMap::new(),
            notes: Vec::new(),
            last_updated: chrono::Utc::now(),
        });
        
        context.tab_contents.insert(tab_id, TabContent {
            tab_id,
            url,
            title,
            text,
            extracted_at: chrono::Utc::now(),
        });
        context.last_updated = chrono::Utc::now();
        
        Ok(())
    }
    
    /// Add a note to project context
    pub async fn add_note(&self, project_id: Ulid, title: String, content: String, tags: Vec<String>) -> OxideResult<Ulid> {
        let mut contexts = self.project_contexts.write().await;
        let context = contexts.entry(project_id).or_insert_with(|| ProjectContext {
            project_id,
            tab_contents: HashMap::new(),
            notes: Vec::new(),
            last_updated: chrono::Utc::now(),
        });
        
        let note_id = Ulid::new();
        let now = chrono::Utc::now();
        
        context.notes.push(Note {
            id: note_id,
            title,
            content,
            tags,
            created_at: now,
            updated_at: now,
        });
        context.last_updated = now;
        
        Ok(note_id)
    }
    
    /// Remove a tab from context
    pub async fn remove_tab(&self, project_id: Ulid, tab_id: Ulid) -> OxideResult<()> {
        if let Some(context) = self.project_contexts.write().await.get_mut(&project_id) {
            context.tab_contents.remove(&tab_id);
            context.last_updated = chrono::Utc::now();
        }
        Ok(())
    }
    
    /// Get or create project context
    async fn get_or_create_context(&self, project_id: Ulid) -> OxideResult<ProjectContext> {
        let contexts = self.project_contexts.read().await;
        if let Some(ctx) = contexts.get(&project_id) {
            Ok(ctx.clone())
        } else {
            drop(contexts);
            let mut contexts = self.project_contexts.write().await;
            let ctx = contexts.entry(project_id).or_insert_with(|| ProjectContext {
                project_id,
                tab_contents: HashMap::new(),
                notes: Vec::new(),
                last_updated: chrono::Utc::now(),
            });
            Ok(ctx.clone())
        }
    }
    
    /// Build context text for AI
    async fn build_context(&self, context: &ProjectContext) -> OxideResult<String> {
        let mut parts = Vec::new();
        
        // Add tabs
        if !context.tab_contents.is_empty() {
            parts.push("=== OPEN TABS ===".into());
            for (tab_id, tab) in &context.tab_contents {
                parts.push(format!(
                    "Tab {}: {} ({})\n{}",
                    tab_id, tab.title, tab.url, tab.text
                ));
            }
        }
        
        // Add notes
        if !context.notes.is_empty() {
            parts.push("=== NOTES ===".into());
            for note in &context.notes {
                parts.push(format!(
                    "Note: {}\nTags: {}\n{}",
                    note.title,
                    note.tags.join(", "),
                    note.content
                ));
            }
        }
        
        if parts.is_empty() {
            Ok("No project context available.".into())
        } else {
            Ok(parts.join("\n\n"))
        }
    }
}