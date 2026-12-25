import AppKit

let runningBoards = NSRunningApplication.runningApplications(withBundleIdentifier: Bundle.main.bundleIdentifier ?? "")
  .filter { $0 != .current }

if let folder = UserDefaults.standard.string(forKey: "icons") {
  writeIcons(to: URL(fileURLWithPath: folder))
} else if let board = runningBoards.first {
  board.activate(options: [])
} else {
  let app = NSApplication.shared
  let board = BoardApp()
  app.setActivationPolicy(.regular)
  app.delegate = board
  app.run()
}
