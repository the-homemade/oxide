//! Global hotkey management

use oxide_core::{Config, OxideError, OxideResult, types::PanicLockConfig};
use crate::app::{AppCommand, HotkeyAction};
use tokio::sync::mpsc;
use global_hotkey::{
    GlobalHotKeyManager, GlobalHotKeyEvent,
    hotkey::{HotKey, Modifiers, Code},
};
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
        // Register Ctrl+[ and Ctrl+] - simplified as two separate keys
        // In practice, chord detection would be more complex
        
        // Left bracket
        let hotkey1 = HotKey::new(
            Some(Modifiers::CONTROL),
            Code::BracketLeft,
        );
        self.manager.register(hotkey1)?;
        self.hotkeys.push(hotkey1);
        
        // Right bracket
        let hotkey2 = HotKey::new(
            Some(Modifiers::CONTROL),
            Code::BracketRight,
        );
        self.manager.register(hotkey2)?;
        self.hotkeys.push(hotkey2);
        
        info!("Registered panic lock hotkeys: Ctrl+[ and Ctrl+]");
        Ok(())
    }

    fn register_hotkey(&mut self, key_str: &str, action: HotkeyAction) -> OxideResult<()> {
        let (modifiers, code) = parse_hotkey(key_str)?;
        let hotkey = HotKey::new(Some(modifiers), code);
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
            // We need to track which hotkey corresponds to which action
            // For now, use a simplified approach
            let action = match event.id {
                id if id == HotKey::new(Some(Modifiers::CONTROL), Code::KeyK).id() => HotkeyAction::CommandBar,
                id if id == HotKey::new(Some(Modifiers::CONTROL), Code::KeyN).id() => HotkeyAction::NewWindow,
                id if id == HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyN).id() => HotkeyAction::NewPrivateWindow,
                id if id == HotKey::new(Some(Modifiers::CONTROL), Code::BracketLeft).id() 
                    || id == HotKey::new(Some(Modifiers::CONTROL), Code::BracketRight).id() => {
                    // For panic lock, simplified detection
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

fn parse_hotkey(key_str: &str) -> OxideResult<(Modifiers, Code)> {
    let parts: Vec<&str> = key_str.split('+').collect();
    let mut modifiers = Modifiers::empty();
    let mut code = None;
    
    for part in parts {
        match part.trim().to_lowercase().as_str() {
            "ctrl" | "control" => modifiers |= Modifiers::CONTROL,
            "shift" => modifiers |= Modifiers::SHIFT,
            "alt" => modifiers |= Modifiers::ALT,
            "meta" | "cmd" | "super" => modifiers |= Modifiers::SUPER,
            key => {
                code = Some(parse_code(key)?);
            }
        }
    }
    
    Ok((modifiers, code.ok_or_else(|| OxideError::Hotkey(global_hotkey::Error::UnrecognizedHotKeyCode("missing key".into())))?))
}

fn parse_code(key: &str) -> OxideResult<Code> {
    use Code::*;
    
    Ok(match key.to_lowercase().as_str() {
        "a" => KeyA,
        "b" => KeyB,
        "c" => KeyC,
        "d" => KeyD,
        "e" => KeyE,
        "f" => KeyF,
        "g" => KeyG,
        "h" => KeyH,
        "i" => KeyI,
        "j" => KeyJ,
        "k" => KeyK,
        "l" => KeyL,
        "m" => KeyM,
        "n" => KeyN,
        "o" => KeyO,
        "p" => KeyP,
        "q" => KeyQ,
        "r" => KeyR,
        "s" => KeyS,
        "t" => KeyT,
        "u" => KeyU,
        "v" => KeyV,
        "w" => KeyW,
        "x" => KeyX,
        "y" => KeyY,
        "z" => KeyZ,
        "0" => Digit0,
        "1" => Digit1,
        "2" => Digit2,
        "3" => Digit3,
        "4" => Digit4,
        "5" => Digit5,
        "6" => Digit6,
        "7" => Digit7,
        "8" => Digit8,
        "9" => Digit9,
        "f1" => F1,
        "f2" => F2,
        "f3" => F3,
        "f4" => F4,
        "f5" => F5,
        "f6" => F6,
        "f7" => F7,
        "f8" => F8,
        "f9" => F9,
        "f10" => F10,
        "f11" => F11,
        "f12" => F12,
        "escape" | "esc" => Escape,
        "tab" => Tab,
        "space" => Space,
        "enter" => Enter,
        "backspace" => Backspace,
        "delete" => Delete,
        "left" => ArrowLeft,
        "right" => ArrowRight,
        "up" => ArrowUp,
        "down" => ArrowDown,
        "home" => Home,
        "end" => End,
        "pageup" => PageUp,
        "pagedown" => PageDown,
        "[" | "bracketleft" => BracketLeft,
        "]" | "bracketright" => BracketRight,
        "\\" | "backslash" => Backslash,
        ";" | "semicolon" => Semicolon,
        "'" | "quote" => Quote,
        "`" | "backquote" => Backquote,
        "," | "comma" => Comma,
        "." | "period" => Period,
        "/" | "slash" => Slash,
        "-" | "minus" => Minus,
        "=" | "equal" => Equal,
        _ => return Err(OxideError::Hotkey(global_hotkey::Error::UnrecognizedHotKeyCode(key.into()))),
    })
}