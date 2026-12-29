#!/usr/bin/env python3
"""An agent that talks without a model, for bench-app.py.

It speaks as much of the Agent Client Protocol as CresoEdit needs to connect a chat. A prompt is
answered once the file next to it exists (`bench-app.py` creates it): then it writes a few words
every 20 ms, always the same ones, until the file is gone.
"""

import json
import sys
import threading
import time
from pathlib import Path

START = Path(sys.argv[0]).resolve().parent / "stream"
PAUSE = 0.02  # as fast as agents answer that nobody can read along with
PARAGRAPH = ("The step moves the check into a function of its own, so the caller no longer repeats "
             "it. Nothing else depends on the **old order**, and `value` keeps its meaning.\n\n")
CODE = "```rust\nfn step(value: usize) -> usize {\n    value + 1\n}\n```\n\n"
lock = threading.Lock()


def send(message: dict) -> None:
    with lock:
        sys.stdout.write(json.dumps({"jsonrpc": "2.0", **message}) + "\n")
        sys.stdout.flush()


def words():
    while True:
        parts = (PARAGRAPH * 3 + CODE).split(" ")
        for index in range(0, len(parts), 2):
            yield " ".join(parts[index:index + 2]) + " "


def answer(number, session: str) -> None:
    while not START.exists():
        time.sleep(0.02)
    due = time.monotonic()
    for text in words():
        if not START.exists():
            break
        send({"method": "session/update", "params": {"sessionId": session, "update": {
            "sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}}})
        due += PAUSE
        time.sleep(max(0.0, due - time.monotonic()))
    send({"id": number, "result": {"stopReason": "end_turn"}})


def main() -> None:
    if "acp" not in sys.argv[1:]:
        print("1.0.0")  # the question for the version, the account, or the models
        return
    for line in sys.stdin:
        request = json.loads(line)
        method, number = request.get("method"), request.get("id")
        if number is None or method is None:
            continue
        if method == "session/prompt":
            arguments = (number, request["params"]["sessionId"])
            threading.Thread(target=answer, args=arguments, daemon=True).start()
        elif method == "initialize":
            send({"id": number, "result": {"protocolVersion": 1, "agentCapabilities": {}}})
        elif method == "session/new":
            send({"id": number, "result": {"sessionId": "bench"}})
        else:
            send({"id": number, "result": {}})


if __name__ == "__main__":
    main()
