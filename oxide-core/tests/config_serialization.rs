use oxide_core::config::*;
use oxide_core::types::*;

#[test]
fn test_keybind_action_serialization() {
    let action = KeybindAction::TabAction(TabAction::New);
    let toml = toml::to_string(&action).expect("Failed to serialize KeybindAction");
    println!("KeybindAction:\n{}", toml);
}

#[test]
fn test_keybind_serialization() {
    let keybind = Keybind { 
        id: Ulid::new(), 
        key: "Ctrl+T".into(), 
        action: KeybindAction::TabAction(TabAction::New), 
        when: KeybindWhen::Always, 
        enabled: true 
    };
    let toml = toml::to_string(&keybind).expect("Failed to serialize Keybind");
    println!("Keybind:\n{}", toml);
}

#[test]
fn test_shortcuts_config_serialization() {
    let config = ShortcutsConfig::default();
    let toml = toml::to_string(&config).expect("Failed to serialize ShortcutsConfig");
    println!("ShortcutsConfig:\n{}", toml);
}