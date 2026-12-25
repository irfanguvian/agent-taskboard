import AppKit
import Carbon.HIToolbox
import WebKit

let boardAddress = URL(string: UserDefaults.standard.string(forKey: "board") ?? "http://127.0.0.1:7777/")!
let boardRetryWait: TimeInterval = 1
let secondWayWait: TimeInterval = 0.3
let chromeProfile = "Default"
let notRunningPage = """
  <body style="font: 17px -apple-system; display: grid; place-content: center; height: 90vh; color: #6e6e73; background: Canvas; color-scheme: light dark">
  The board is not running. This window opens it as soon as it is back.</body>
  """

func isAnotherApp(_ app: NSRunningApplication?) -> Bool {
  guard let app else { return false }
  return app.activationPolicy == .regular && app.bundleIdentifier != Bundle.main.bundleIdentifier
}

func getAppOfTopWindow() -> NSRunningApplication? {
  let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
  return windows.lazy
    .filter { $0[kCGWindowLayer as String] as? Int == 0 }
    .compactMap { $0[kCGWindowOwnerPID as String] as? pid_t }
    .compactMap { NSRunningApplication(processIdentifier: $0) }
    .first(where: isAnotherApp)
}

func isOnBoard(_ link: URL) -> Bool {
  link.scheme == boardAddress.scheme && link.host == boardAddress.host && link.port == boardAddress.port
}

func openInChrome(_ link: URL) {
  guard link.scheme == "http" || link.scheme == "https" else { return }
  guard let chrome = NSWorkspace.shared.urlForApplication(withBundleIdentifier: "com.google.Chrome") else {
    NSWorkspace.shared.open(link)
    return
  }
  let settings = NSWorkspace.OpenConfiguration()
  settings.arguments = ["--profile-directory=\(chromeProfile)", link.absoluteString]
  settings.createsNewApplicationInstance = true
  NSWorkspace.shared.openApplication(at: chrome, configuration: settings) { _, _ in
    DispatchQueue.main.async {
      NSRunningApplication.runningApplications(withBundleIdentifier: "com.google.Chrome").first?.activate(options: [])
    }
  }
}

final class BoardPage: WKWebView {
  override func cancelOperation(_ sender: Any?) {}
}

final class BoardWindow: NSWindow {
  override func keyDown(with event: NSEvent) {
    if event.keyCode != UInt16(kVK_Escape) { super.keyDown(with: event) }
  }
}

final class BoardApp: NSObject, NSApplicationDelegate, NSWindowDelegate, WKNavigationDelegate, WKUIDelegate, WKScriptMessageHandler {
  let window = BoardWindow(
    contentRect: NSRect(x: 80, y: 80, width: 1280, height: 800),
    styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
    backing: .buffered,
    defer: false
  )
  let page: WKWebView
  var openLink: (URL) -> Void = openInChrome
  private(set) var lastApp: NSRunningApplication?
  private var lastJump: Date?
  private var shortcut: EventHotKeyRef?

  override init() {
    let settings = WKWebViewConfiguration()
    settings.websiteDataStore = .nonPersistent()
    page = BoardPage(frame: .zero, configuration: settings)
    super.init()
    settings.userContentController.add(self, name: "badge")
    lastApp = isAnotherApp(NSWorkspace.shared.frontmostApplication) ? NSWorkspace.shared.frontmostApplication : getAppOfTopWindow()
  }

  func applicationDidFinishLaunching(_ notification: Notification) {
    makeMenu()
    listenForShortcut()
    NSWorkspace.shared.notificationCenter.addObserver(
      self, selector: #selector(rememberApp), name: NSWorkspace.didActivateApplicationNotification, object: nil)
    page.navigationDelegate = self
    page.uiDelegate = self
    window.title = "Taskboard"
    window.contentView = page
    window.delegate = self
    window.collectionBehavior = [.fullScreenPrimary]
    window.isReleasedWhenClosed = false
    window.isRestorable = false
    loadBoard()
    showBoard()
    window.toggleFullScreen(nil)
  }

  func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
    showBoard()
    return false
  }

  func applicationDidBecomeActive(_ notification: Notification) {
    window.makeFirstResponder(page)
  }

  func windowWillClose(_ notification: Notification) {
    NSApp.terminate(nil)
  }

  @objc func loadBoard() {
    page.load(URLRequest(url: boardAddress, cachePolicy: .reloadIgnoringLocalCacheData))
  }

  private func showBoard() {
    NSApp.activate(ignoringOtherApps: true)
    window.makeKeyAndOrderFront(nil)
  }

  @objc private func rememberApp(_ notification: Notification) {
    let app = notification.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication
    if isAnotherApp(app) { lastApp = app }
  }

  private func listenForShortcut() {
    var kind = EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
    let me = Unmanaged.passUnretained(self).toOpaque()
    InstallEventHandler(
      GetApplicationEventTarget(),
      { _, _, board in
        Unmanaged<BoardApp>.fromOpaque(board!).takeUnretainedValue().jump()
        return noErr
      }, 1, &kind, me, nil)
    let id = EventHotKeyID(signature: OSType(0x5442_5244), id: 1)
    let status = RegisterEventHotKey(UInt32(kVK_Space), UInt32(optionKey), id, GetApplicationEventTarget(), 0, &shortcut)
    if status != noErr { NSLog("Option Space is not available: \(status)") }
  }

  func jump() {
    let jumpedAt = Date()
    let isToBoard = !NSApp.isActive
    lastJump = jumpedAt
    if isToBoard {
      showBoard()
    } else {
      guard let lastApp, !lastApp.isTerminated else { return }
      if #available(macOS 14.0, *) { NSApp.yieldActivation(to: lastApp) }
      lastApp.activate(options: [])
    }
    DispatchQueue.main.asyncAfter(deadline: .now() + secondWayWait) {
      guard self.lastJump == jumpedAt, NSApp.isActive != isToBoard else { return }
      self.jumpBySystem(to: isToBoard ? Bundle.main.bundleURL : self.lastApp?.bundleURL)
    }
  }

  private func jumpBySystem(to app: URL?) {
    guard let app else { return }
    let settings = NSWorkspace.OpenConfiguration()
    settings.activates = true
    settings.addsToRecentItems = false
    NSWorkspace.shared.openApplication(at: app, configuration: settings)
  }

  func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
    guard message.frameInfo.isMainFrame, let count = message.body as? Int else { return }
    NSApp.dockTile.badgeLabel = count > 0 ? String(count) : nil
  }

  func webView(
    _ webView: WKWebView, decidePolicyFor action: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
  ) {
    guard action.targetFrame?.isMainFrame == true, let link = action.request.url, link.scheme != "about", !isOnBoard(link) else {
      decisionHandler(.allow)
      return
    }
    decisionHandler(.cancel)
    openLink(link)
  }

  func webView(
    _ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for action: WKNavigationAction,
    windowFeatures: WKWindowFeatures
  ) -> WKWebView? {
    if let link = action.request.url { openLink(link) }
    return nil
  }

  func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
    guard (error as NSError).code != NSURLErrorCancelled else { return }
    if page.url?.host != nil || page.url == nil { page.loadHTMLString(notRunningPage, baseURL: nil) }
    DispatchQueue.main.asyncAfter(deadline: .now() + boardRetryWait, execute: loadBoard)
  }

  func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
    loadBoard()
  }

  private func makeMenu() {
    let main = NSMenu()
    func addMenu(_ title: String, _ items: [(String, Selector, String)]) {
      let menu = NSMenu(title: title)
      for (name, action, key) in items { menu.addItem(withTitle: name, action: action, keyEquivalent: key) }
      let item = NSMenuItem()
      item.submenu = menu
      main.addItem(item)
    }
    addMenu("Taskboard", [
      ("Reload", #selector(loadBoard), "r"),
      ("Hide Taskboard", #selector(NSApplication.hide(_:)), "h"),
      ("Quit Taskboard", #selector(NSApplication.terminate(_:)), "q"),
    ])
    addMenu("Edit", [
      ("Undo", Selector(("undo:")), "z"),
      ("Redo", Selector(("redo:")), "Z"),
      ("Cut", #selector(NSText.cut(_:)), "x"),
      ("Copy", #selector(NSText.copy(_:)), "c"),
      ("Paste", #selector(NSText.paste(_:)), "v"),
      ("Select All", #selector(NSText.selectAll(_:)), "a"),
    ])
    addMenu("Window", [
      ("Minimize", #selector(NSWindow.performMiniaturize(_:)), "m"),
      ("Full Screen", #selector(NSWindow.toggleFullScreen(_:)), "f"),
    ])
    main.items.last?.submenu?.items.last?.keyEquivalentModifierMask = [.command, .control]
    NSApp.mainMenu = main
  }
}
