//! Global hotkey management

use oxide_core::{Config, OxideError, OxideResult, types::PanicLockConfig};
use crate::app::{AppCommand, HotkeyAction};
use tokio::sync::mpsc;
use global_hotkey::{GlobalHotKeyManager, GlobalHotKeyEvent, HotKey};
use std::sync::Arc;
use std::str::FromStr;
use tracing::{info, warn, error};

/// Manages global hotkeys
pub struct HotkeyManager {
    manager: GlobalHotKeyManager,
    hotkeys: Vec<HotKey>,
    app_command_tx: mpsc::UnboundedSender<AppCommand>,
}

impl HotkeyManager {
    pub fn new(config: &Config, app_command_tx: mpsc::UnboundedSender<AppCommand>) -> OxideResult<Self> {
        let manager = GlobalHotKeyManager::new()
            .map_err(|e| OxideError::Hotkey(e))?;
        
        let mut hotkeys = Vec::new();
        let mut hotkey_manager = Self {
            manager,
            hotkeys,
            app_command_tx,
        };
        
        // Register configured hotkeys
        hotkey_manager.register_hotkeys(config)?;
        
        // Start event listener
        hotkey_manager.start_listener();
        
        Ok(hotkey_manager)
    }

    fn register_hotkeys(&mut self, config: &Config) -> OxideResult<()> {
        // Panic lock hotkey (Ctrl+[ + ])
        if config.advanced.experimental_flags.get("panic_lock").copied().unwrap_or(true) {
            self.register_panic_lock(&config.advanced.experimental_flags)?;
        }
        
        // Command bar (Ctrl+K)
        if config.shortcuts.command_bar_enabled {
            self.register_hotkey("Ctrl+K", HotkeyAction::CommandBar)?;
        }
        
        // New window (Ctrl+N)
        self.register_hotkey("Ctrl+N", HotkeyAction::NewWindow)?;
        
        // New private window (Ctrl+Shift+N)
        self.register_hotkey("Ctrl+Shift+N", HotkeyAction::NewPrivateWindow)?;
        
        Ok(())
    }

    fn register_panic_lock(&mut self, _flags: &std::collections::HashMap<String, bool>) -> OxideResult<()> {
        // Register Ctrl+[ + ] - this is a chord, need special handling
        // For now, register as two separate keys that must be pressed together
        // In practice, we'd use a chord detection library
        
        // Left bracket
        let hotkey1 = HotKey::new(
            Some(global_hotkey::Modifiers::CONTROL),
            global_hotkey::KeyCode::BracketLeft,
        )?;
        self.manager.register(hotkey1)?;
        self.hotkeys.push(hotkey1);
        
        // Right bracket
        let hotkey2 = HotKey::new(
            Some(global_hotkey::Modifiers::CONTROL),
            global_hotkey::KeyCode::BracketRight,
        )?;
        self.manager.register(hotkey2)?;
        self.hotkeys.push(hotkey2);
        
        info!("Registered panic lock hotkeys: Ctrl+[ and Ctrl+]");
        Ok(())
    }

    fn register_hotkey(&mut self, key_str: &str, action: HotkeyAction) -> OxideResult<()> {
        let (modifiers, key_code) = parse_hotkey(key_str)?;
        let hotkey = HotKey::new(Some(modifiers), key_code)?;
        self.manager.register(hotkey)?;
        self.hotkeys.push(hotkey);
        info!("Registered hotkey: {} -> {:?}", key_str, action);
        Ok(())
    }

    fn start_listener(&self) {
        let app_command_tx = self.app_command_tx.clone();
        
        // Listen for global hotkey events
        std::thread::spawn(move || {
            let receiver = GlobalHotKeyEvent::receiver();
            for event in receiver {
                if let Err(e) = Self::handle_event(event, &app_command_tx) {
                    error!("Hotkey event error: {}", e);
                }
            }
        });
    }

    fn handle_event(event: GlobalHotKeyEvent, app_command_tx: &mpsc::UnboundedSender<AppCommand>) -> OxideResult<()> {
        if event.state == global_hotkey::HotKeyState::Pressed {
            // Map hotkey ID to action
            // This is simplified - in practice you'd track which hotkey was pressed
            let action = match event.id {
                id if id == global_hotkey::HotKey::new(Some(global_hotkey::Modifiers::CONTROL), global_hotkey::KeyCode::KeyK).unwrap().id() => HotkeyAction::CommandBar,
                id if id == global_hotkey::HotKey::new(Some(global_hotkey::Modifiers::CONTROL), global_hotkey::KeyCode::KeyN).unwrap().id() => HotkeyAction::NewWindow,
                id if id == global_hotkey::HotKey::new(Some(global_hotkey::Modifiers::CONTROL | global_hotkey::Modifiers::SHIFT), global_hotkey::KeyCode::KeyN).unwrap().id() => HotkeyAction::NewPrivateWindow,
                id if id == global_hotkey::HotKey::new(Some(global_hotkey::Modifiers::CONTROL), global_hotkey::KeyCode::BracketLeft).unwrap().id() 
                    || id == global_hotkey::HotKey::new(Some(global_hotkey::Modifiers::CONTROL), global_hotkey::KeyCode::BracketRight).unwrap().id() => {
                    // For panic lock, we need to detect chord - simplified here
                    HotkeyAction::PanicLock
                }
                _ => return Ok(()),
            };
            
            let _ = app_command_tx.send(AppCommand::HotkeyTriggered {
                action,
                response_tx: tokio::sync::oneshot::channel().0,
            });
        }
        Ok(())
    }
}

fn parse_hotkey(key_str: &str) -> OxideResult<(global_hotkey::Modifiers, global_hotkey::KeyCode)> {
    let parts: Vec<&str> = key_str.split('+').collect();
    let mut modifiers = global_hotkey::Modifiers::empty();
    let mut key_code = None;
    
    for part in parts {
        match part.trim().to_lowercase().as_str() {
            "ctrl" | "control" => modifiers |= global_hotkey::Modifiers::CONTROL,
            "shift" => modifiers |= global_hotkey::Modifiers::SHIFT,
            "alt" => modifiers |= global_hotkey::Modifiers::ALT,
            "meta" | "cmd" | "super" => modifiers |= global_hotkey::Modifiers::META,
            key => {
                key_code = Some(parse_key_code(key)?);
            }
        }
    }
    
    Ok((modifiers, key_code.ok_or_else(|| OxideError::Hotkey(global_hotkey::Error::InvalidKeyCode))?))
}

fn parse_key_code(key: &str) -> OxideResult<global_hotkey::KeyCode> {
    use global_hotkey::KeyCode;
    
    Ok(match key.to_lowercase().as_str() {
        "a" => KeyCode::KeyA,
        "b" => KeyCode::KeyB,
        "c" => KeyCode::KeyC,
        "d" => KeyCode::KeyD,
        "e" => KeyCode::KeyE,
        "f" => KeyCode::KeyF,
        "g" => KeyCode::KeyG,
        "h" => KeyCode::KeyH,
        "i" => KeyCode::KeyI,
        "j" => KeyCode::KeyJ,
        "k" => KeyCode::KeyK,
        "l" => KeyCode::KeyL,
        "m" => KeyCode::KeyM,
        "n" => KeyCode::KeyN,
        "o" => KeyCode::KeyO,
        "p" => KeyCode::KeyP,
        "q" => KeyCode::KeyQ,
        "r" => KeyCode::KeyR,
        "s" => KeyCode::KeyS,
        "t" => KeyCode::KeyT,
        "u" => KeyCode::KeyU,
        "v" => KeyCode::KeyV,
        "w" => KeyCode::KeyW,
        "x" => KeyCode::KeyX,
        "y" => KeyCode::KeyY,
        "z" => KeyCode::KeyZ,
        "0" => KeyCode::Digit0,
        "1" => KeyCode::Digit1,
        "2" => KeyCode::Digit2,
        "3" => KeyCode::Digit3,
        "4" => KeyCode::Digit4,
        "5" => KeyCode::Digit5,
        "6" => KeyCode::Digit6,
        "7" => KeyCode::Digit7,
        "8" => KeyCode::Digit8,
        "9" => KeyCode::Digit9,
        "f1" => KeyCode::F1,
        "f2" => KeyCode::F2,
        "f3" => KeyCode::F3,
        "f4" => KeyCode::F4,
        "f5" => KeyCode::F5,
        "f6" => KeyCode::F6,
        "f7" => KeyCode::F7,
        "f8" => KeyCode::F8,
        "f9" => KeyCode::F9,
        "f10" => KeyCode::F10,
        "f11" => KeyCode::F11,
        "f12" => KeyCode::F12,
        "escape" | "esc" => KeyCode::Escape,
        "tab" => KeyCode::Tab,
        "space" => KeyCode::Space,
        "enter" => KeyCode::Enter,
        "backspace" => KeyCode::Backspace,
        "delete" => KeyCode::Delete,
        "left" => KeyCode::ArrowLeft,
        "right" => KeyCode::ArrowRight,
        "up" => KeyCode::ArrowUp,
        "down" => KeyCode::ArrowDown,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "pageup" => KeyCode::PageUp,
        "pagedown" => KeyCode::PageDown,
        "[" | "bracketleft" => KeyCode::BracketLeft,
        "]" | "bracketright" => KeyCode::BracketRight,
        "\\" | "backslash" => KeyCode::Backslash,
        ";" | "semicolon" => KeyCode::Semicolon,
        "'" | "quote" => KeyCode::Quote,
        "`" | "backquote" => KeyCode::Backquote,
        "," | "comma" => KeyCode::Comma,
        "." | "period" => KeyCode::Period,
        "/" | "slash" => KeyCode::Slash,
        "-" | "minus" => KeyCode::Minus,
        "=" | "equal" => KeyCode::Equal,
        _ => return Err(OxideError::Hotkey(global_hotkey::Error::InvalidKeyCode)),
    })
}