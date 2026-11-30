// Clicks in Lightfolder's grid and presses Page Down a number of times, as a
// person paging through their photos would. smoke-test-mac.sh uses it to
// measure memory after many thumbnails have been on screen.
//
//     page-grid <how many times>
//
// Ends with code 2, having done nothing, if this Mac does not let a script
// press keys.

import CoreGraphics
import Foundation

let pages = CommandLine.arguments.dropFirst().first.flatMap { Int($0) } ?? 200

guard CGPreflightPostEventAccess() else {
    print("This Mac does not let a script click or press keys.")
    exit(2)
}

let options: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
let windows = CGWindowListCopyWindowInfo(options, kCGNullWindowID) as? [[String: Any]] ?? []
let window = windows.first { window in
    (window[kCGWindowLayer as String] as? Int) == 0
        && (window[kCGWindowOwnerName as String] as? String ?? "").lowercased() == "lightfolder"
}
guard let bounds = window?[kCGWindowBounds as String] as? [String: Any],
    let left = (bounds["X"] as? NSNumber)?.doubleValue,
    let top = (bounds["Y"] as? NSNumber)?.doubleValue,
    let width = (bounds["Width"] as? NSNumber)?.doubleValue,
    let height = (bounds["Height"] as? NSNumber)?.doubleValue
else {
    print("No Lightfolder window was found.")
    exit(1)
}

// A point inside the grid: right of the folder list, halfway down.
let point = CGPoint(x: left + width * 0.7, y: top + height * 0.5)
for kind in [CGEventType.leftMouseDown, CGEventType.leftMouseUp] {
    CGEvent(mouseEventSource: nil, mouseType: kind, mouseCursorPosition: point, mouseButton: .left)?
        .post(tap: .cghidEventTap)
    usleep(100_000)
}
usleep(400_000)

let pageDown: CGKeyCode = 121
for _ in 0..<pages {
    for down in [true, false] {
        CGEvent(keyboardEventSource: nil, virtualKey: pageDown, keyDown: down)?.post(tap: .cghidEventTap)
    }
    usleep(30_000)
}
print("Pressed Page Down \(pages) times.")
