//! Optional, local-only automation bridge for AI-assisted playtesting.
//!
//! Enabled with `--features dev-bridge`. It uses Bevy's own [`RemotePlugin`]
//! (the Bevy Remote Protocol, BRP) and adds a small set of `alpha/*` convenience
//! methods on top of the built-in ECS methods:
//!
//! * `alpha/state` — current app state, window size, cursor and queue length.
//! * `alpha/ui` — visible UI text with its logical window position. This lets a
//!   client find and click labels without taking desktop screenshots.
//! * `alpha/key` — queue a key press/release/tap.
//! * `alpha/mouse` — queue a cursor move, click, button press/release, scroll or
//!   drag in logical window coordinates.
//! * `alpha/screenshot` — capture the game window natively after the queued
//!   input, saving a PNG and returning its path.
//! * `alpha/combat` — end a fight at once: `{"outcome": "win"}` wipes out the
//!   hostile ships, `{"outcome": "lose"}` the player's and its allies. Only in
//!   `Combat`; it sets hull structure to zero, so nothing blows up on screen.
//! * `alpha/quit` — exit the game cleanly.
//!
//! Inputs are applied over the next few frames by a normal Bevy system, which
//! keeps the ordered press/release semantics that `bevy_picking` expects. The
//! server binds to loopback and is compiled out entirely without the feature.

use std::collections::VecDeque;
use std::path::PathBuf;

use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::mouse::{MouseButton, MouseButtonInput, MouseScrollUnit, MouseWheel};
use bevy::input::touch::TouchPhase;
use bevy::input::{ButtonState, InputSystems};
use bevy::prelude::*;
use bevy::remote::http::RemoteHttpPlugin;
use bevy::remote::{BrpError, BrpResult, RemotePlugin, error_codes};
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::ui::{ComputedNode, UiGlobalTransform};
use bevy::window::{CursorMoved, PrimaryWindow, WindowEvent};
use serde_json::{Value, json};

use crate::ship::fleet::Tactical;
use crate::ship::{Health, Team};
use crate::state::{AppState, Paused};
use crate::ui::menu::SelectedScenario;

const DEFAULT_PORT: u16 = 15702;

pub(crate) struct DevBridgePlugin;

impl Plugin for DevBridgePlugin {
    fn build(&self, app: &mut App) {
        let port = std::env::var("ALPHA_BRIDGE_PORT")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(DEFAULT_PORT);

        app.init_resource::<DevBridgeQueue>()
            .add_systems(PreUpdate, run_bridge_steps.after(InputSystems))
            .add_plugins((
                RemotePlugin::default()
                    .with_method_main("alpha/state", state_handler)
                    .with_method_main("alpha/ui", ui_handler)
                    .with_method_main("alpha/key", key_handler)
                    .with_method_main("alpha/mouse", mouse_handler)
                    .with_method_main("alpha/screenshot", screenshot_handler)
                    .with_method_main("alpha/combat", combat_handler)
                    .with_method_main("alpha/quit", quit_handler),
                RemoteHttpPlugin::default().with_port(port),
            ));

        info!("dev bridge listening on http://127.0.0.1:{port} (feature `dev-bridge`)");
    }
}

#[derive(Resource, Default)]
struct DevBridgeQueue {
    steps: VecDeque<BridgeStep>,
    /// Keeps the synthetic cursor alive while the OS cursor is elsewhere.
    virtual_cursor: Option<Vec2>,
}

enum BridgeStep {
    Key {
        key: KeyCode,
        state: ButtonState,
    },
    Cursor(Vec2),
    Mouse {
        button: MouseButton,
        state: ButtonState,
    },
    Scroll {
        x: f32,
        y: f32,
    },
    Screenshot(PathBuf),
    Wait,
}

/// The character a letter, digit, space or backspace key types.
fn typed_key(key: KeyCode) -> Option<Key> {
    match key {
        KeyCode::Space => return Some(Key::Space),
        KeyCode::Backspace => return Some(Key::Backspace),
        _ => {}
    }
    let name = format!("{key:?}");
    let character = name
        .strip_prefix("Key")
        .or_else(|| name.strip_prefix("Digit"))
        .filter(|rest| rest.len() == 1)?
        .to_lowercase();
    Some(Key::Character(character.as_str().into()))
}

/// Executes one queued step per frame. Running after [`InputSystems`] means a
/// press is visible to gameplay in the same frame, while releases happen on a
/// later frame so `just_pressed` / `just_released` behave like real input.
#[allow(clippy::too_many_arguments)]
fn run_bridge_steps(
    mut queue: ResMut<DevBridgeQueue>,
    mut commands: Commands,
    mut windows: Query<(Entity, &mut Window), With<PrimaryWindow>>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut mouse_buttons: ResMut<ButtonInput<MouseButton>>,
    mut window_events: MessageWriter<WindowEvent>,
    mut mouse_events: MessageWriter<MouseButtonInput>,
    mut text_events: MessageWriter<KeyboardInput>,
    mut wheel_events: MessageWriter<MouseWheel>,
) {
    let mut window = windows.single_mut().ok();

    // Bevy may clear the window cursor when the OS cursor leaves the window.
    // Reapply the synthetic cursor every frame so aiming and `cursor_world`
    // keep seeing the test pointer.
    if let (Some(cursor), Some((_, window))) = (queue.virtual_cursor, window.as_mut()) {
        window.set_cursor_position(Some(cursor));
    }

    let Some(step) = queue.steps.pop_front() else {
        return;
    };
    let Some((window_entity, mut window)) = window else {
        return;
    };

    match step {
        BridgeStep::Key { key, state } => {
            // Text fields read key messages, not the key state.
            if let Some(logical_key) = typed_key(key) {
                text_events.write(KeyboardInput {
                    key_code: key,
                    logical_key,
                    state,
                    text: None,
                    repeat: false,
                    window: window_entity,
                });
            }
            match state {
                ButtonState::Pressed => keys.press(key),
                ButtonState::Released => keys.release(key),
            }
        }
        BridgeStep::Cursor(position) => {
            // Keep Bevy's logical cursor in sync so aiming and `cursor_world`
            // see the synthetic pointer, not the user's desktop cursor.
            queue.virtual_cursor = Some(position);
            window.set_cursor_position(Some(position));
            window_events.write(WindowEvent::CursorMoved(CursorMoved {
                window: window_entity,
                position,
                delta: None,
            }));
        }
        BridgeStep::Mouse { button, state } => {
            let event = MouseButtonInput {
                button,
                state,
                window: window_entity,
            };
            window_events.write(WindowEvent::MouseButtonInput(event));
            mouse_events.write(event);
            match state {
                ButtonState::Pressed => mouse_buttons.press(button),
                ButtonState::Released => mouse_buttons.release(button),
            }
        }
        BridgeStep::Scroll { x, y } => {
            let event = MouseWheel {
                unit: MouseScrollUnit::Line,
                x,
                y,
                window: window_entity,
                phase: TouchPhase::Moved,
            };
            window_events.write(WindowEvent::MouseWheel(event));
            wheel_events.write(event);
        }
        BridgeStep::Screenshot(path) => {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            commands
                .spawn(Screenshot::primary_window())
                .observe(save_to_disk(path));
        }
        BridgeStep::Wait => {}
    }
}

// --------------------------------------------------------------------------
// BRP methods
// --------------------------------------------------------------------------

#[allow(clippy::unnecessary_wraps)]
fn state_handler(
    In(_params): In<Option<Value>>,
    state: Res<State<AppState>>,
    paused: Res<Paused>,
    tactical: Res<Tactical>,
    selected: Res<SelectedScenario>,
    queue: Res<DevBridgeQueue>,
    windows: Query<&Window, With<PrimaryWindow>>,
) -> BrpResult {
    let window = windows.single().ok();
    let cursor = window.and_then(Window::cursor_position);
    Ok(json!({
        "state": format!("{:?}", state.get()),
        "paused": paused.0,
        "tactical": tactical.active,
        "selected_scenario": selected.0.as_ref().map(ToString::to_string),
        "window": window.map(|window| json!({
            "width": window.width(),
            "height": window.height(),
            "scale_factor": window.scale_factor(),
        })),
        "cursor": cursor.map(|cursor| json!({"x": cursor.x, "y": cursor.y})),
        "queued_steps": queue.steps.len(),
    }))
}

#[allow(clippy::unnecessary_wraps)]
fn ui_handler(
    In(params): In<Option<Value>>,
    texts: Query<(
        &Text,
        &ComputedNode,
        &UiGlobalTransform,
        Option<&InheritedVisibility>,
    )>,
    window: Query<&Window, With<PrimaryWindow>>,
) -> BrpResult {
    // Physical pixels to logical window pixels, the coordinates `alpha/mouse`
    // takes. Not the node's own inverse scale, which also undoes `UiScale`.
    let to_window = 1.0
        / window
            .single()
            .map_or(1.0, Window::scale_factor)
            .max(f32::EPSILON);
    let filter = params
        .as_ref()
        .and_then(|params| params.get("contains"))
        .and_then(Value::as_str)
        .map(str::to_lowercase);

    let mut nodes = Vec::new();
    for (text, computed, transform, visibility) in &texts {
        if visibility.is_some_and(|visibility| !visibility.get()) {
            continue;
        }
        let content = text.0.trim();
        if content.is_empty() {
            continue;
        }
        if filter
            .as_ref()
            .is_some_and(|filter| !content.to_lowercase().contains(filter))
        {
            continue;
        }
        let center = transform.translation * to_window;
        let size = computed.size * to_window;
        nodes.push(json!({
            "text": content,
            "x": center.x,
            "y": center.y,
            "width": size.x,
            "height": size.y,
        }));
    }
    Ok(Value::Array(nodes))
}

fn combat_handler(
    In(params): In<Option<Value>>,
    state: Res<State<AppState>>,
    mut ships: Query<(&Team, &mut Health)>,
) -> BrpResult {
    if *state.get() != AppState::Combat {
        return Err(invalid_params("not in a fight"));
    }
    let outcome = params
        .as_ref()
        .and_then(|params| params.get("outcome"))
        .and_then(Value::as_str)
        .ok_or_else(|| invalid_params("missing `outcome` (win or lose)"))?;
    let doomed = match outcome {
        "win" => Team::Hostile,
        "lose" => Team::Player,
        other => {
            return Err(invalid_params(format!(
                "unknown outcome `{other}` (use win or lose)"
            )));
        }
    };
    let mut count = 0;
    for (team, mut health) in &mut ships {
        if *team == doomed {
            health.structure.current = 0.0;
            count += 1;
        }
    }
    Ok(json!({ "destroyed": count }))
}

#[allow(
    clippy::unnecessary_wraps,
    reason = "BRP handlers must return BrpResult"
)]
fn quit_handler(In(_): In<Option<Value>>, mut exit: MessageWriter<AppExit>) -> BrpResult {
    exit.write(AppExit::Success);
    Ok(json!({ "quitting": true }))
}

fn key_handler(In(params): In<Option<Value>>, mut queue: ResMut<DevBridgeQueue>) -> BrpResult {
    let params = params.ok_or_else(|| invalid_params("missing key params"))?;
    let key_value = params
        .get("key")
        .ok_or_else(|| invalid_params("missing `key`"))?;
    let key = parse_key(key_value)?;
    let action = params
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("tap");

    match action {
        "tap" => {
            queue.steps.push_back(BridgeStep::Key {
                key,
                state: ButtonState::Pressed,
            });
            queue.steps.push_back(BridgeStep::Key {
                key,
                state: ButtonState::Released,
            });
            queue.steps.push_back(BridgeStep::Wait);
        }
        "down" => queue.steps.push_back(BridgeStep::Key {
            key,
            state: ButtonState::Pressed,
        }),
        "up" => queue.steps.push_back(BridgeStep::Key {
            key,
            state: ButtonState::Released,
        }),
        other => {
            return Err(invalid_params(format!(
                "unknown key action `{other}` (use tap, down or up)"
            )));
        }
    }

    Ok(json!({
        "key": key_value,
        "action": action,
        "queued_steps": queue.steps.len(),
    }))
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]
fn mouse_handler(
    In(params): In<Option<Value>>,
    mut queue: ResMut<DevBridgeQueue>,
    windows: Query<&Window, With<PrimaryWindow>>,
) -> BrpResult {
    let params = params.unwrap_or(Value::Null);
    let action = params
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("click");
    let window = windows.single().ok();
    let default = window.and_then(Window::cursor_position).unwrap_or_else(|| {
        window.map_or(Vec2::new(640.0, 360.0), |window| {
            Vec2::new(window.width() * 0.5, window.height() * 0.5)
        })
    });
    let x = number(&params, "x").unwrap_or(default.x);
    let y = number(&params, "y").unwrap_or(default.y);
    let position = Vec2::new(x, y);
    let button = params
        .get("button")
        .map_or_else(|| Ok(MouseButton::Left), parse_mouse_button)?;

    match action {
        "move" => {
            queue.steps.push_back(BridgeStep::Cursor(position));
            queue.steps.push_back(BridgeStep::Wait);
        }
        "click" => {
            queue.steps.push_back(BridgeStep::Cursor(position));
            queue.steps.push_back(BridgeStep::Wait);
            queue.steps.push_back(BridgeStep::Mouse {
                button,
                state: ButtonState::Pressed,
            });
            queue.steps.push_back(BridgeStep::Mouse {
                button,
                state: ButtonState::Released,
            });
            queue.steps.push_back(BridgeStep::Wait);
        }
        "down" => {
            queue.steps.push_back(BridgeStep::Cursor(position));
            queue.steps.push_back(BridgeStep::Wait);
            queue.steps.push_back(BridgeStep::Mouse {
                button,
                state: ButtonState::Pressed,
            });
        }
        "up" => {
            queue.steps.push_back(BridgeStep::Mouse {
                button,
                state: ButtonState::Released,
            });
            queue.steps.push_back(BridgeStep::Wait);
        }
        "detach" => {
            queue.virtual_cursor = None;
        }
        "scroll" => {
            let dx = number(&params, "dx").unwrap_or(0.0);
            let dy = number(&params, "dy").unwrap_or(0.0);
            queue.steps.push_back(BridgeStep::Cursor(position));
            queue.steps.push_back(BridgeStep::Wait);
            queue.steps.push_back(BridgeStep::Scroll { x: dx, y: dy });
            queue.steps.push_back(BridgeStep::Wait);
        }
        "drag" => {
            let end = Vec2::new(
                number(&params, "to_x").ok_or_else(|| invalid_params("missing `to_x`"))?,
                number(&params, "to_y").ok_or_else(|| invalid_params("missing `to_y`"))?,
            );
            let steps = number(&params, "steps")
                .map_or(6.0, f32::abs)
                .clamp(2.0, 32.0);
            let steps = steps as u32;
            queue.steps.push_back(BridgeStep::Cursor(position));
            queue.steps.push_back(BridgeStep::Wait);
            queue.steps.push_back(BridgeStep::Mouse {
                button,
                state: ButtonState::Pressed,
            });
            for index in 1..=steps {
                let t = index as f32 / steps as f32;
                queue
                    .steps
                    .push_back(BridgeStep::Cursor(position.lerp(end, t)));
            }
            queue.steps.push_back(BridgeStep::Mouse {
                button,
                state: ButtonState::Released,
            });
            queue.steps.push_back(BridgeStep::Wait);
        }
        other => {
            return Err(invalid_params(format!(
                "unknown mouse action `{other}` (use move, click, down, up, scroll, drag or detach)"
            )));
        }
    }

    Ok(json!({
        "action": action,
        "button": format!("{button:?}"),
        "queued_steps": queue.steps.len(),
    }))
}

#[allow(clippy::unnecessary_wraps)]
fn screenshot_handler(
    In(params): In<Option<Value>>,
    mut queue: ResMut<DevBridgeQueue>,
    mut counter: Local<u64>,
) -> BrpResult {
    let path = params
        .as_ref()
        .and_then(|params| params.get("path"))
        .and_then(Value::as_str)
        .map_or_else(
            || {
                *counter += 1;
                std::env::temp_dir().join(format!(
                    "alpha-bridge-{}-{}.png",
                    std::process::id(),
                    *counter
                ))
            },
            PathBuf::from,
        );
    let path = if path.extension().is_none() {
        path.with_extension("png")
    } else {
        path
    };
    // Avoid confusing a fresh request with a stale file from an earlier run.
    let _ = std::fs::remove_file(&path);
    queue.steps.push_back(BridgeStep::Screenshot(path.clone()));
    Ok(json!({
        "path": path.display().to_string(),
        "queued": true,
    }))
}

// --------------------------------------------------------------------------
// Parameter parsing
// --------------------------------------------------------------------------

fn invalid_params(message: impl Into<String>) -> BrpError {
    BrpError {
        code: error_codes::INVALID_PARAMS,
        message: message.into(),
        data: None,
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
fn number(params: &Value, key: &str) -> Option<f32> {
    params
        .get(key)
        .and_then(Value::as_f64)
        .map(|value| value as f32)
}

fn parse_key(value: &Value) -> Result<KeyCode, BrpError> {
    let name = value
        .as_str()
        .ok_or_else(|| invalid_params("`key` must be a string"))?;
    let canonical = canonical_key_name(name);
    serde_json::from_value(Value::String(canonical)).map_err(|_| {
        invalid_params(format!(
            "unknown key `{name}`; use Bevy KeyCode variant names such as Enter, Escape, KeyW or ArrowUp"
        ))
    })
}

fn canonical_key_name(name: &str) -> String {
    match name {
        "esc" => "Escape".to_owned(),
        "return" => "Enter".to_owned(),
        "up" => "ArrowUp".to_owned(),
        "down" => "ArrowDown".to_owned(),
        "left" => "ArrowLeft".to_owned(),
        "right" => "ArrowRight".to_owned(),
        "shift" => "ShiftLeft".to_owned(),
        "ctrl" | "control" => "ControlLeft".to_owned(),
        "alt" => "AltLeft".to_owned(),
        "meta" | "super" => "SuperLeft".to_owned(),
        _ if name.len() == 1
            && name
                .chars()
                .all(|character| character.is_ascii_alphabetic()) =>
        {
            format!("Key{}", name.to_ascii_uppercase())
        }
        _ if name.len() == 1 && name.chars().all(|character| character.is_ascii_digit()) => {
            format!("Digit{name}")
        }
        _ if name.len() > 1 && name.starts_with('f') && name[1..].parse::<u8>().is_ok() => {
            format!("F{}", &name[1..])
        }
        _ => name.to_owned(),
    }
}

fn parse_mouse_button(value: &Value) -> Result<MouseButton, BrpError> {
    let name = value
        .as_str()
        .ok_or_else(|| invalid_params("`button` must be a string"))?;
    let canonical = match name.to_ascii_lowercase().as_str() {
        "left" | "primary" => "Left",
        "right" | "secondary" => "Right",
        "middle" => "Middle",
        "back" => "Back",
        "forward" => "Forward",
        _ => name,
    };
    serde_json::from_value(Value::String(canonical.to_owned())).map_err(|_| {
        invalid_params(format!(
            "unknown mouse button `{name}` (use left, right, middle, back or forward)"
        ))
    })
}
