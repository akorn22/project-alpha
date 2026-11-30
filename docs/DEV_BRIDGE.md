# Dev bridge (optional)

The game can expose a local control endpoint for AI-assisted playtesting. It is
built on Bevy's own [Bevy Remote Protocol](https://docs.rs/bevy_remote) (BRP)
and adds a few `alpha/*` convenience methods for input, UI lookup and native
screenshots.

The bridge is **off by default**. Normal builds do not compile it, do not link
`bevy_remote` or `serde_json`, and pay no runtime cost. It is a development tool,
not a shipping feature.

## Running

```sh
cargo dev-bridge     # cargo run -p alpha-game --features fast-compile,dev-bridge
```

The server binds to loopback only and logs:

```text
dev bridge listening on http://127.0.0.1:15702 (feature `dev-bridge`)
```

Set `ALPHA_BRIDGE_PORT` to use another port. Bevy also starts its render-subapp
listener on the fixed `15703` port, as usual for `RemoteHttpPlugin`.

## Talking to it

Requests are JSON-RPC 2.0 `POST`s to the root URL. The helper script is the
easiest client:

```sh
python3 tools/alpha_bridge.py state
python3 tools/alpha_bridge.py key Enter
python3 tools/alpha_bridge.py ui "Pale Wing"
python3 tools/alpha_bridge.py click 68 168
python3 tools/alpha_bridge.py shot /tmp/alpha.png
python3 tools/alpha_bridge.py quit
```

`shot` waits until the PNG exists and prints its path. Raw requests work too:

```sh
curl -s http://127.0.0.1:15702/ \
  -H 'Content-Type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"alpha/state"}'
```

All built-in BRP methods (`world.query`, `world.get_resources`,
`world.write_message`, `world.spawn_entity`, …) are also available. `rpc.discover`
lists everything.

## `alpha/*` methods

### `alpha/state`

Returns the current `AppState`, pause/tactical flags, selected scenario, logical
window size, the internal cursor position and the number of queued input steps.

### `alpha/ui`

Returns visible UI text nodes with their centre and size in **logical window
pixels**. Optional params: `{"contains": "text"}`.

This is the intended way to find menu and hangar controls: query by label, then
click its `x`/`y` with `alpha/mouse`.

### `alpha/key`

Queue a key event. Params:

```json
{"key": "Enter", "action": "tap"}
```

`action` is `tap` (default), `down` or `up`. Keys are Bevy `KeyCode` variant
names such as `Enter`, `Escape`, `Space`, `KeyW`, `ArrowUp`, `Delete`, `F5`,
`Digit1`. Common aliases such as `esc`, `return`, `w`, `up` and `shift` also
work.

### `alpha/mouse`

Queue mouse actions in logical window coordinates. Params:

```json
{"action": "click", "x": 640, "y": 360, "button": "left"}
```

Actions:

* `move` — move the synthetic cursor.
* `click` — move, press and release.
* `down` / `up` — press or release a button.
* `scroll` — move (if `x`/`y` given) and scroll; use `dx`/`dy` in lines.
* `drag` — move to `x`/`y`, press, drag to `to_x`/`to_y` over optional `steps`,
  then release.
* `detach` — stop overriding the in-game cursor (useful when a human takes over
  the running dev build again).

Buttons are `left` (default), `right`, `middle`, `back` and `forward`.

The bridge sets Bevy's internal `Window` cursor, not the desktop cursor. Mouse
events go through `bevy_picking`, so the game does not need focus and the user's
pointer is untouched.

### `alpha/screenshot`

Queue a native render capture after all currently queued input, then return its
path immediately. Optional `{"path": "/tmp/foo.png"}`; otherwise a unique PNG in
the system temp directory is used.

The capture uses Bevy's `Screenshot` API, so it contains exactly the game window
and nothing from the desktop. The file is written asynchronously; poll for it or
use `tools/alpha_bridge.py shot`.

Screenshots require the game window to be present/rendered. A minimized or fully
occluded window can produce a black capture; keep it visible but unfocused.

### `alpha/quit`

Exit the game cleanly (writes `AppExit::Success`). The game may close before the
response arrives; `tools/alpha_bridge.py quit` tolerates that and returns once the
bridge stops answering.

## Input timing

Input methods enqueue steps; one step runs per frame after Bevy's input systems.
A tap is press, release, wait. A click is move, wait, press, release, wait. This
preserves the frame ordering `bevy_picking` needs for hover/click/drag events,
without moving the real mouse or stealing window focus.

`alpha/screenshot` is appended to the same queue, so this sequence captures the
result of the click:

```sh
python3 tools/alpha_bridge.py click 590 570
python3 tools/alpha_bridge.py shot /tmp/picker.png
```

## Security

The endpoint is intended for local development only. It binds to `127.0.0.1`
and can alter game state through BRP. Do not enable `dev-bridge` in distributed
builds.
