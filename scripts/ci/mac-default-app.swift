// Prints the name of the app this Mac opens a file with when it is
// double-clicked in Finder, or nothing if no app is set for its kind.
// smoke-test-mac.sh compares it with what a double-click in Lightfolder
// opened.
//
//     mac-default-app <file>

import AppKit

guard CommandLine.arguments.count == 2 else {
    print("usage: mac-default-app <file>")
    exit(1)
}
let file = URL(fileURLWithPath: CommandLine.arguments[1])
if let app = NSWorkspace.shared.urlForApplication(toOpen: file) {
    print(app.deletingPathExtension().lastPathComponent)
}
