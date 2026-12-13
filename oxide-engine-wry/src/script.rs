//! Script injection and evaluation utilities

use oxide_core::{OxideError, OxideResult, ScriptWorld, ScriptResult};
use wry::WebView;
use std::sync::Arc;

/// Script manager for injecting and evaluating scripts
pub struct ScriptManager {
    webview: Arc<WebView>,
}

impl ScriptManager {
    pub fn new(webview: Arc<WebView>) -> Self {
        Self { webview }
    }

    /// Execute a script in the specified world
    pub async fn execute(&self, script: &str, world: ScriptWorld) -> OxideResult<ScriptResult> {
        match world {
            ScriptWorld::Main => {
                // Execute in main world (page context)
                self.webview.evaluate_script(script)
                    .map_err(|e| OxideError::Script(e.to_string()))?;
                Ok(ScriptResult { value: None, exception: None })
            }
            ScriptWorld::Isolated => {
                // Execute in isolated world (extension context)
                // wry doesn't directly support isolated worlds
                // Would need to use a unique namespace
                let isolated_script = format!(
                    "(function() {{ const __oxide_isolated = {{}}; {} }})();",
                    script
                );
                self.webview.evaluate_script(&isolated_script)
                    .map_err(|e| OxideError::Script(e.to_string()))?;
                Ok(ScriptResult { value: None, exception: None })
            }
        }
    }

    /// Evaluate a script and return the result as JSON
    pub async fn evaluate(&self, script: &str, world: ScriptWorld) -> OxideResult<serde_json::Value> {
        let result_script = format!("JSON.stringify({})", script);
        
        let result = self.webview.evaluate_script(&result_script)
            .map_err(|e| OxideError::Script(e.to_string()))?;
        
        serde_json::from_str(&result)
            .map_err(|e| OxideError::Script(format!("Failed to parse script result: {}", e)))
    }

    /// Inject a content script (runs at document_start, document_end, or document_idle)
    pub async fn inject_content_script(&self, script: &str, run_at: &str) -> OxideResult<()> {
        let wrapper = match run_at {
            "document_start" => format!(
                "if (document.readyState === 'loading') {{ {} }} else {{ document.addEventListener('DOMContentLoaded', () => {{ {} }}); }}",
                script, script
            ),
            "document_end" => format!(
                "if (document.readyState === 'complete') {{ {} }} else {{ window.addEventListener('load', () => {{ {} }}); }}",
                script, script
            ),
            "document_idle" => format!(
                "if (document.readyState === 'complete') {{ setTimeout(() => {{ {} }}, 0); }} else {{ window.addEventListener('load', () => {{ setTimeout(() => {{ {} }}, 0); }}); }}",
                script, script
            ),
            _ => script.to_string(),
        };
        
        self.webview.evaluate_script(&wrapper)
            .map_err(|e| OxideError::Script(e.to_string()))?;
        
        Ok(())
    }

    /// Get page text content
    pub async fn get_page_text(&self) -> OxideResult<String> {
        self.evaluate("document.body.innerText", ScriptWorld::Main).await
            .map(|v| v.as_str().unwrap_or("").to_string())
    }

    /// Get page HTML
    pub async fn get_page_html(&self) -> OxideResult<String> {
        self.evaluate("document.documentElement.outerHTML", ScriptWorld::Main).await
            .map(|v| v.as_str().unwrap_or("").to_string())
    }

    /// Take screenshot (platform-specific)
    pub async fn screenshot(&self, _format: crate::engine::ScreenshotFormat, _area: Option<crate::engine::ScreenshotArea>) -> OxideResult<Vec<u8>> {
        // Would need platform-specific implementation
        Ok(vec![])
    }

    /// Print to PDF
    pub async fn print_to_pdf(&self, _options: crate::engine::PrintOptions) -> OxideResult<Vec<u8>> {
        // wry supports this on some platforms via webview.print()
        Ok(vec![])
    }
}

/// Common script snippets
pub mod snippets {
    /// Get all text content from page
    pub const GET_PAGE_TEXT: &str = r#"
        (function() {
            const walker = document.createTreeWalker(
                document.body,
                NodeFilter.SHOW_TEXT,
                null,
                false
            );
            let text = '';
            while (walker.nextNode()) {
                text += walker.currentNode.textContent + ' ';
            }
            return text.trim();
        })()
    "#;

    /// Get readable article content (Mozilla Readability-like)
    pub const GET_READABLE_CONTENT: &str = r#"
        (function() {
            // Simplified readability extraction
            const article = document.querySelector('article') || document.querySelector('[role="main"]') || document.body;
            const clone = article.cloneNode(true);
            
            // Remove scripts, styles, ads
            clone.querySelectorAll('script, style, nav, header, footer, aside, .ad, .advertisement, [class*="ad-"]').forEach(el => el.remove());
            
            return clone.innerText.trim();
        })()
    "#;

    /// Get all links on page
    pub const GET_LINKS: &str = r#"
        (function() {
            return Array.from(document.querySelectorAll('a[href]')).map(a => ({
                href: a.href,
                text: a.innerText.trim(),
                title: a.title
            }));
        })()
    "#;

    /// Get all images on page
    pub const GET_IMAGES: &str = r#"
        (function() {
            return Array.from(document.querySelectorAll('img[src]')).map(img => ({
                src: img.src,
                alt: img.alt,
                width: img.naturalWidth,
                height: img.naturalHeight
            }));
        })()
    "#;

    /// Find element by selector and return info
    pub const FIND_ELEMENT: &str = r#"
        (function(selector) {
            const el = document.querySelector(selector);
            if (!el) return null;
            const rect = el.getBoundingClientRect();
            return {
                tagName: el.tagName,
                id: el.id,
                className: el.className,
                text: el.innerText.trim().substring(0, 200),
                rect: { x: rect.x, y: rect.y, width: rect.width, height: rect.height },
                attributes: Object.fromEntries(
                    Array.from(el.attributes).map(a => [a.name, a.value])
                )
            };
        })()
    "#;

    /// Highlight element (for element picker)
    pub const HIGHLIGHT_ELEMENT: &str = r#"
        (function(selector) {
            const el = document.querySelector(selector);
            if (!el) return false;
            el.style.outline = '2px solid #EE8434';
            el.style.outlineOffset = '2px';
            el.scrollIntoView({ behavior: 'smooth', block: 'center' });
            return true;
        })()
    "#;

    /// Remove highlight
    pub const REMOVE_HIGHLIGHT: &str = r#"
        (function(selector) {
            const el = document.querySelector(selector);
            if (!el) return false;
            el.style.outline = '';
            el.style.outlineOffset = '';
            return true;
        })()
    "#;
}