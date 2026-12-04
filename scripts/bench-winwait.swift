// Waits until a process owns an on-screen app window, without Accessibility rights.
//
// Usage: bench-winwait <timeout-seconds> <pid> [<pid> ...]
// Exits 0 when any of the given PIDs owns a normal-layer window of at least
// 200x150 points, 1 on timeout. Used by scripts/bench-editors.py.
import CoreGraphics
import Foundation

let args = CommandLine.arguments.dropFirst()
guard let timeout = args.first.flatMap(Double.init) else {
    FileHandle.standardError.write(Data("usage: bench-winwait <timeout> <pid>...\n".utf8))
    exit(2)
}
let pids = Set(args.dropFirst().compactMap { Int32($0) })
let deadline = Date().addingTimeInterval(timeout)

func hasWindow() -> Bool {
    let options: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
    guard let list = CGWindowListCopyWindowInfo(options, kCGNullWindowID) as? [[String: Any]] else {
        return false
    }
    for info in list {
        guard let owner = info[kCGWindowOwnerPID as String] as? Int32, pids.contains(owner),
              let layer = info[kCGWindowLayer as String] as? Int, layer == 0,
              let bounds = info[kCGWindowBounds as String] as? [String: Double],
              (bounds["Width"] ?? 0) >= 200, (bounds["Height"] ?? 0) >= 150
        else { continue }
        return true
    }
    return false
}

while Date() < deadline {
    if hasWindow() { exit(0) }
    usleep(10_000)
}
exit(1)
