// Clicks and presses keys in Lightfolder's window, as a person would.
// smoke-test-mac.sh uses it to try the right-click menu and to press the
// keys a web browser would act on.
//
//     mac-input <step> [<step> ...]
//
// Steps, done in order:
//     click <across> <down>       left click; both are fractions of the window, 0 to 1
//     rightclick <across> <down>  right click at that point
//     doubleclick <across> <down> left double-click at that point
//     key <name>                  one of: down, up, home, end, return, escape, f5, a letter or digit
//                                 or "=", each optionally after "cmd+" and "shift+"
//     type <text>                 types the text
//     wait <milliseconds>
//
// Ends with code 2, having done nothing, if this Mac does not let a script
// click or press keys.

import CoreGraphics
import Foundation

func fail(_ message: String) -> Never {
    print(message)
    exit(1)
}

guard CGPreflightPostEventAccess() else {
    print("This Mac does not let a script click or press keys.")
    exit(2)
}

func lightfolderWindow() -> CGRect {
    let options: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
    let windows = CGWindowListCopyWindowInfo(options, kCGNullWindowID) as? [[String: Any]] ?? []
    // The largest, so that a save dialog attached to the window is not
    // taken for the window itself.
    var best = CGRect.zero
    for window in windows {
        guard (window[kCGWindowLayer as String] as? Int) == 0,
            (window[kCGWindowOwnerName as String] as? String ?? "").lowercased() == "lightfolder",
            let bounds = window[kCGWindowBounds as String] as? [String: Any],
            let left = (bounds["X"] as? NSNumber)?.doubleValue,
            let top = (bounds["Y"] as? NSNumber)?.doubleValue,
            let width = (bounds["Width"] as? NSNumber)?.doubleValue,
            let height = (bounds["Height"] as? NSNumber)?.doubleValue
        else { continue }
        if width * height > best.width * best.height {
            best = CGRect(x: left, y: top, width: width, height: height)
        }
    }
    if best.isEmpty { fail("No Lightfolder window was found.") }
    return best
}

func point(_ across: String, _ down: String) -> CGPoint {
    guard let across = Double(across), let down = Double(down) else {
        fail("A point is two numbers between 0 and 1.")
    }
    let window = lightfolderWindow()
    return CGPoint(x: window.minX + window.width * across, y: window.minY + window.height * down)
}

func press(_ button: CGMouseButton, at point: CGPoint) {
    let (down, up): (CGEventType, CGEventType) =
        button == .right ? (.rightMouseDown, .rightMouseUp) : (.leftMouseDown, .leftMouseUp)
    CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: point, mouseButton: button)?
        .post(tap: .cghidEventTap)
    usleep(100_000)
    for kind in [down, up] {
        CGEvent(mouseEventSource: nil, mouseType: kind, mouseCursorPosition: point, mouseButton: button)?
            .post(tap: .cghidEventTap)
        usleep(100_000)
    }
}

// Two presses close together, the second marked as the second of a pair,
// which is how the Mac tells a double-click from two clicks.
func doubleClick(at point: CGPoint) {
    CGEvent(mouseEventSource: nil, mouseType: .mouseMoved, mouseCursorPosition: point, mouseButton: .left)?
        .post(tap: .cghidEventTap)
    usleep(100_000)
    for count in 1...2 {
        for kind in [CGEventType.leftMouseDown, CGEventType.leftMouseUp] {
            let event = CGEvent(
                mouseEventSource: nil, mouseType: kind, mouseCursorPosition: point, mouseButton: .left)
            event?.setIntegerValueField(.mouseEventClickState, value: Int64(count))
            event?.post(tap: .cghidEventTap)
            usleep(40_000)
        }
    }
}

// The numbers the Mac's keyboard gives its keys.
let keyCodes: [String: CGKeyCode] = [
    "down": 125, "up": 126, "left": 123, "right": 124, "home": 115, "end": 119, "return": 36, "escape": 53, "f5": 96,
    "a": 0, "c": 8, "f": 3, "g": 5, "p": 35, "r": 15, "u": 32, "v": 9, "y": 16,
    "=": 24, "-": 27, "0": 29, "[": 33, "]": 30,
]

func key(_ name: String) {
    var parts = name.lowercased().components(separatedBy: "+")
    // "cmd+=" splits into "cmd" and "=", and a lone "+" is not a key here.
    let last = parts.removeLast()
    guard let code = keyCodes[last] else { fail("Unknown key: \(name)") }
    var flags: CGEventFlags = []
    for held in parts {
        switch held {
        case "cmd": flags.insert(.maskCommand)
        case "shift": flags.insert(.maskShift)
        default: fail("Unknown key: \(name)")
        }
    }
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down)
        event?.flags = flags
        event?.post(tap: .cghidEventTap)
        usleep(40_000)
    }
}

func type(_ text: String) {
    for character in text {
        let units = Array(String(character).utf16)
        for down in [true, false] {
            let event = CGEvent(keyboardEventSource: nil, virtualKey: 0, keyDown: down)
            event?.keyboardSetUnicodeString(stringLength: units.count, unicodeString: units)
            event?.post(tap: .cghidEventTap)
            usleep(15_000)
        }
    }
}

var steps = Array(CommandLine.arguments.dropFirst())
func next(_ what: String) -> String {
    if steps.isEmpty { fail("Missing \(what).") }
    return steps.removeFirst()
}

while !steps.isEmpty {
    let step = steps.removeFirst()
    switch step {
    case "click":
        press(.left, at: point(next("a point"), next("a point")))
    case "rightclick":
        press(.right, at: point(next("a point"), next("a point")))
    case "doubleclick":
        doubleClick(at: point(next("a point"), next("a point")))
    case "key":
        key(next("a key"))
    case "type":
        type(next("the text"))
    case "wait":
        usleep(UInt32(next("a time")).map { $0 * 1000 } ?? 0)
    default:
        fail("Unknown step: \(step)")
    }
    usleep(150_000)
}
