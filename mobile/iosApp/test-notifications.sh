#!/bin/sh
# Checks on a Mac that the notification extension reads what a real CresoEdit encrypted. An extension
# cannot be tested from the shared code, so this compiles the part that decrypts with a small test.
set -eu

cd "$(dirname "$0")"
OUT="$(mktemp -d)"
trap 'rm -rf -- "$OUT"' EXIT
cat >"$OUT/main.swift" <<'SWIFT'
import Foundation

struct Fixture: Decodable {
    let key: String
    let message: String
}

var failed = false
func check(_ what: String, _ isRight: Bool) {
    if isRight { return }
    print("FAILED: \(what)")
    failed = true
}

let fixture = try JSONDecoder().decode(Fixture.self, from: Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1])))
let wrong = String(repeating: "A", count: 43)
// As the shared code stores them.
func keys(_ computers: String) -> NotificationKeys? {
    NotificationKeys.parse(Data("{\"show_names\":true,\"computers\":{\(computers)}}".utf8))
}

let two = keys("\"other\":{\"key\":\"\(wrong)\"},\"pc_1\":{\"key\":\"\(fixture.key)\",\"muted\":true}")
check("the setting is read", two?.showNames == true)
let read = two?.read(fixture.message)
check("the key tells which computer it was", read?.computer == "pc_1")
check("a computer that was turned off is still known", read?.isMuted == true)
check("the target", read?.message.workspaceId == "ws-1" && read?.message.chatId == "chat-1" && read?.message.kind == "approval")
check("the text", read?.message.title == "Fix the cart" && read?.message.project == "shop" && read?.message.text.hasSuffix("\"büro\" 🚀") == true)

let right = keys("\"pc_1\":{\"key\":\"\(fixture.key)\"}")
check("a key that was not turned off", right?.read(fixture.message)?.isMuted == false)
check("another key", keys("\"pc_1\":{\"key\":\"\(wrong)\"}")?.read(fixture.message) == nil)
check("a broken key", keys("\"pc_1\":{\"key\":\"?\"}")?.read(fixture.message) == nil)
for other in ["", "AAAA", "not base64!", String(fixture.message.dropLast(8)) + "AAAAAAAA"] {
    check("a changed message", right?.read(other) == nil)
}
check("no JSON", NotificationKeys.parse(Data("?".utf8)) == nil)
if failed { exit(1) }
print("The extension reads notifications.")
SWIFT
xcrun swiftc -o "$OUT/test" Notifications/ReadNotification.swift "$OUT/main.swift"
"$OUT/test" ../../crates/creso-remote/tests/api-fixtures/push.json
