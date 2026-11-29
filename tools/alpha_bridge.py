#!/usr/bin/env python3
"""Small client for the optional Project Alpha dev bridge.

Start the game with:

    cargo run -p alpha-game --features dev-bridge

Then use this script, or post JSON-RPC to http://127.0.0.1:15702/ yourself.
The bridge is loopback-only and is not present in normal builds.
"""

from __future__ import annotations

import json
import os
import sys
import time
import urllib.request
from collections.abc import Callable

URL = os.environ.get("ALPHA_BRIDGE_URL", "http://127.0.0.1:15702/")

Command = Callable[[list[str]], object]
COMMANDS: dict[str, Command] = {}


def command(name: str) -> Callable[[Command], Command]:
    """Register a CLI handler under the given command name."""

    def register(handler: Command) -> Command:
        COMMANDS[name] = handler
        return handler

    return register


def rpc(method: str, params: dict | None = None) -> object:
    payload: dict[str, object] = {"jsonrpc": "2.0", "id": 1, "method": method}
    if params is not None:
        payload["params"] = params
    request = urllib.request.Request(
        URL,
        data=json.dumps(payload).encode(),
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    with urllib.request.urlopen(request, timeout=10) as response:
        result = json.load(response)
    if "error" in result:
        raise SystemExit(json.dumps(result["error"]))
    return result["result"]


def poll_screenshot(path: str) -> str:
    deadline = time.monotonic() + 10.0
    while time.monotonic() < deadline:
        if os.path.exists(path) and os.path.getsize(path) > 0:
            return path
        time.sleep(0.05)
    raise SystemExit(f"screenshot did not appear within 10s: {path}")


def require(args: list[str], count: int) -> None:
    if len(args) < count:
        raise SystemExit(f"not enough arguments: expected at least {count}")


def usage() -> None:
    print(
        """usage: alpha_bridge.py <command> [args]

  state
  ui [contains]
  key <KeyCode> [tap|down|up]
  click <x> <y> [left|right|middle]
  move <x> <y>
  down <x> <y> [button]
  up [button]
  scroll <x> <y> <dy> [dx]
  drag <x> <y> <to_x> <to_y> [steps] [button]
  detach                      # stop overriding the in-game cursor
  shot [path]                 # waits until the PNG exists, prints the path
  win | lose                  # ends the fight in the arena at once
  quit                        # exits the game, waits until the bridge is gone
  rpc <method> [json-params]  # arbitrary BRP request
"""
    )


@command("state")
def state(_args: list[str]) -> object:
    return rpc("alpha/state")


@command("ui")
def ui(args: list[str]) -> object:
    return rpc("alpha/ui", {"contains": args[0]} if args else None)


@command("key")
def key(args: list[str]) -> object:
    require(args, 1)
    params = {"key": args[0]}
    if len(args) > 1:
        params["action"] = args[1]
    return rpc("alpha/key", params)


@command("click")
def click(args: list[str]) -> object:
    require(args, 2)
    params = {"action": "click", "x": float(args[0]), "y": float(args[1])}
    if len(args) > 2:
        params["button"] = args[2]
    return rpc("alpha/mouse", params)


@command("move")
def move(args: list[str]) -> object:
    require(args, 2)
    return rpc(
        "alpha/mouse",
        {"action": "move", "x": float(args[0]), "y": float(args[1])},
    )


@command("down")
def down(args: list[str]) -> object:
    require(args, 2)
    params = {"action": "down", "x": float(args[0]), "y": float(args[1])}
    if len(args) > 2:
        params["button"] = args[2]
    return rpc("alpha/mouse", params)


@command("up")
def up(args: list[str]) -> object:
    params = {"action": "up"}
    if args:
        params["button"] = args[0]
    return rpc("alpha/mouse", params)


@command("scroll")
def scroll(args: list[str]) -> object:
    require(args, 3)
    params = {
        "action": "scroll",
        "x": float(args[0]),
        "y": float(args[1]),
        "dy": float(args[2]),
    }
    if len(args) > 3:
        params["dx"] = float(args[3])
    return rpc("alpha/mouse", params)


@command("drag")
def drag(args: list[str]) -> object:
    require(args, 4)
    params = {
        "action": "drag",
        "x": float(args[0]),
        "y": float(args[1]),
        "to_x": float(args[2]),
        "to_y": float(args[3]),
    }
    if len(args) > 4:
        params["steps"] = float(args[4])
    if len(args) > 5:
        params["button"] = args[5]
    return rpc("alpha/mouse", params)


@command("detach")
def detach(_args: list[str]) -> object:
    return rpc("alpha/mouse", {"action": "detach"})


@command("shot")
def shot(args: list[str]) -> str:
    params = {"path": args[0]} if args else None
    result = rpc("alpha/screenshot", params)
    return poll_screenshot(result["path"])


@command("win")
def win_fight(_args: list[str]) -> object:
    return rpc("alpha/combat", {"outcome": "win"})


@command("lose")
def lose_fight(_args: list[str]) -> object:
    return rpc("alpha/combat", {"outcome": "lose"})


@command("quit")
def quit_game(_args: list[str]) -> str:
    try:
        rpc("alpha/quit")
    except OSError:
        pass  # the game may exit before it answers
    deadline = time.monotonic() + 10.0
    while time.monotonic() < deadline:
        try:
            rpc("alpha/state")
        except OSError:
            return "quit"
        time.sleep(0.1)
    raise SystemExit("game still answering 10s after alpha/quit")


@command("rpc")
def raw_rpc(args: list[str]) -> object:
    require(args, 1)
    params = json.loads(args[1]) if len(args) > 1 else None
    return rpc(args[0], params)


def main() -> None:
    if len(sys.argv) < 2:
        usage()
        raise SystemExit(2)
    handler = COMMANDS.get(sys.argv[1])
    if handler is None:
        usage()
        raise SystemExit(2)

    try:
        result = handler(sys.argv[2:])
    except ConnectionRefusedError:
        raise SystemExit(
            f"no dev bridge at {URL}: is the game running with --features dev-bridge?"
        ) from None
    except urllib.error.URLError as error:
        if isinstance(error.reason, ConnectionRefusedError):
            raise SystemExit(
                f"no dev bridge at {URL}: is the game running with --features dev-bridge?"
            ) from None
        raise
    if isinstance(result, str):
        print(result)
    else:
        print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
