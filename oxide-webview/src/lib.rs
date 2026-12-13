//! Oxide Webview — HTML/CSS/JS browser UI

/// Get the main HTML for the browser UI
pub fn get_main_html() -> &'static str {
    include_str!("../index.html")
}

/// Get the new tab page HTML
pub fn get_newtab_html() -> &'static str {
    include_str!("../newtab.html")
}

/// Get the settings page HTML
pub fn get_settings_html() -> &'static str {
    include_str!("../settings.html")
}

/// Get the IPC runtime script
pub fn get_ipc_script() -> &'static str {
    include_str!("../ipc.js")
}

/// Get the main CSS
pub fn get_main_css() -> &'static str {
    include_str!("../styles/main.css")
}

/// Get the theme CSS
pub fn get_theme_css(theme: &str) -> Option<&'static str> {
    match theme {
        "autumn" => Some(include_str!("../themes/autumn.css")),
        "blossom" => Some(include_str!("../themes/blossom.css")),
        "sunny-coast" => Some(include_str!("../themes/sunny-coast.css")),
        "frost" => Some(include_str!("../themes/frost.css")),
        "cybercore" => Some(include_str!("../themes/cybercore.css")),
        _ => None,
    }
}