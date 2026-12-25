import AppKit
import WebKit

final class WindowCheck {
  let board = BoardApp()
  var openedLinks: [String] = []
  var failures = 0

  func check(_ name: String, _ isRight: Bool, _ seen: Any = "") {
    print("\(isRight ? "ok    " : "FAILED") \(name)\(isRight ? "" : ": \(seen)")")
    fflush(stdout)
    if !isRight { failures += 1 }
  }

  func wait(_ seconds: TimeInterval) async {
    try? await Task.sleep(nanoseconds: UInt64(seconds * 1_000_000_000))
  }

  @MainActor func waitUntil(_ limit: TimeInterval, _ isTrue: () async -> Bool) async -> Bool {
    let end = Date().addingTimeInterval(limit)
    while Date() < end {
      if await isTrue() { return true }
      await wait(0.05)
    }
    return await isTrue()
  }

  @MainActor func ask(_ script: String) async -> String {
    let answer = try? await board.page.evaluateJavaScript(script)
    return answer.map { "\($0)" } ?? "nothing"
  }

  @MainActor func press(_ text: String, _ code: UInt16) {
    for kind in [NSEvent.EventType.keyDown, .keyUp] {
      let event = NSEvent.keyEvent(
        with: kind, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
        windowNumber: board.window.windowNumber, context: nil, characters: text, charactersIgnoringModifiers: text,
        isARepeat: false, keyCode: code)
      if let event { NSApp.sendEvent(event) }
    }
  }

  @MainActor var isFull: Bool { board.window.styleMask.contains(.fullScreen) }

  @MainActor var isBoardInFront: Bool { NSApp.isActive && board.window.isOnActiveSpace && board.window.isKeyWindow }

  @MainActor func run() async {
    board.openLink = { [unowned self] in openedLinks.append($0.absoluteString) }
    check("W1 it opens in full screen", await waitUntil(6) { self.isFull && self.isBoardInFront })
    check("W1 it shows the board", await waitUntil(4) { await self.ask("document.title") == "Window Check" })
    check("W1 the page has its keys ready", await waitUntil(2) { await self.ask("typeof keys") == "object" })
    await wait(1.2)
    let first = board.lastApp
    check("W2 the last app is another app", first != nil && first != .current, first as Any)

    press("a", 0)
    check("W3 a key goes to the page", await waitUntil(1) { await self.ask("keys.join()") == "a" }, await ask("keys.join()"))
    press("\u{1b}", 53)
    check("W3 Esc goes to the page", await waitUntil(1) { await self.ask("keys.join()") == "a,Escape" }, await ask("keys.join()"))
    await wait(1)
    check("W3 Esc never closes full screen", isFull)
    board.window.makeFirstResponder(nil)
    press("\u{1b}", 53)
    await wait(1)
    check("W3 Esc never closes full screen, also with no cursor in the page", isFull)
    board.window.makeFirstResponder(board.page)

    let savedPage = boardAddress.appendingPathComponent("page.html").absoluteString
    _ = await ask("document.getElementById('page').click()")
    check("W4 a saved page opens in Chrome", await waitUntil(1) { self.openedLinks == [savedPage] }, openedLinks)
    _ = await ask("document.getElementById('away').click()")
    let expected = [savedPage, "https://example.com/away"]
    check("W4 a link to another site opens in Chrome", await waitUntil(1) { self.openedLinks == expected }, openedLinks)
    _ = await ask("document.getElementById('inside').click()")
    check("W4 a link inside the board stays in the window", await ask("location.hash") == "#projects" && openedLinks.count == 2, openedLinks)

    _ = await ask("webkit.messageHandlers.badge.postMessage(3)")
    check("W5 the Dock shows how many wait", await waitUntil(1) { NSApp.dockTile.badgeLabel == "3" })
    _ = await ask("webkit.messageHandlers.badge.postMessage(0)")
    check("W5 nobody waits, no number", await waitUntil(1) { NSApp.dockTile.badgeLabel == nil })

    for round in 1...2 {
      board.jump()
      let isBack = await waitUntil(2) { NSWorkspace.shared.frontmostApplication == first && !NSApp.isActive }
      check("W2 jump \(round) goes to the last app", isBack, NSWorkspace.shared.frontmostApplication as Any)
      await wait(0.8)
      board.jump()
      check("W2 jump \(round) comes back to the board", await waitUntil(3) { self.isBoardInFront && self.isFull })
      check("W2 the last app is still the same", board.lastApp == first, board.lastApp as Any)
      await wait(0.8)
    }

    print("SERVER OFF")
    fflush(stdout)
    await wait(1)
    board.loadBoard()
    check("W6 the board is off: the window says so", await waitUntil(4) { await self.ask("document.body.innerText").contains("not running") })
    print("SERVER ON")
    fflush(stdout)
    check("W6 the board is back: it opens by itself", await waitUntil(8) { await self.ask("document.title") == "Window Check" })
    print(failures == 0 ? "ALL OK" : "\(failures) FAILED")
    fflush(stdout)
    exit(failures == 0 ? 0 : 1)
  }
}

let app = NSApplication.shared
let windowCheck = WindowCheck()
app.setActivationPolicy(.regular)
app.delegate = windowCheck.board
Task { @MainActor in await windowCheck.run() }
app.run()
