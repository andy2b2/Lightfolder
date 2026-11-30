// Prints one line per ordinary window on screen: "<app name><tab><width>x<height>".
// smoke-test-mac.sh uses it to see whether Lightfolder opened a window.

import CoreGraphics
import Foundation

let options: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
let windows = CGWindowListCopyWindowInfo(options, kCGNullWindowID) as? [[String: Any]] ?? []

for window in windows {
    // Layer 0 holds normal app windows; menus, the Dock and so on use other layers.
    guard (window[kCGWindowLayer as String] as? Int) == 0 else { continue }
    let app = window[kCGWindowOwnerName as String] as? String ?? ""
    let bounds = window[kCGWindowBounds as String] as? [String: Any] ?? [:]
    let width = (bounds["Width"] as? NSNumber)?.intValue ?? 0
    let height = (bounds["Height"] as? NSNumber)?.intValue ?? 0
    print("\(app)\t\(width)x\(height)")
}
