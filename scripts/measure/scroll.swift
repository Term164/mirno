// Opens a page in the web engine of macOS, which is the one the app uses, scrolls its table for some
// seconds and prints the time between frames as JSON. Another browser would measure another engine.
//
//   swift scroll.swift <address> <seconds>

import AppKit
import WebKit

let address = URL(string: CommandLine.arguments[1])!
let seconds = Double(CommandLine.arguments[2])!

let scroll = """
const until = performance.now() + 15000;
let scroller = null;
while (!scroller && performance.now() < until) {
  await new Promise((done) => setTimeout(done, 100));
  scroller = [...document.querySelectorAll("[role=grid] *")].find(
    (part) => getComputedStyle(part).overflowY === "auto" && part.scrollHeight > 100000,
  );
}
if (!scroller) throw new Error("the page has no long table");
scroller.scrollIntoView();
await new Promise((done) => setTimeout(done, 500));
const frames = [];
const end = performance.now() + seconds * 1000;
let last = await new Promise(requestAnimationFrame);
for (let step = 0; performance.now() < end; step += 1) {
  // Mostly as a hand scrolls, and now and then a jump as with the scroll bar.
  scroller.scrollTop += step % 60 === 59 ? 100000 : 60;
  const now = await new Promise(requestAnimationFrame);
  frames.push(now - last);
  last = now;
}
return JSON.stringify({ frames, rows: document.querySelectorAll("[role=row]").length });
"""

@MainActor
final class Page: NSObject, WKNavigationDelegate {
  let view = WKWebView(frame: NSRect(x: 0, y: 0, width: 1280, height: 800))

  func webView(_ view: WKWebView, didFinish navigation: WKNavigation!) {
    view.callAsyncJavaScript(scroll, arguments: ["seconds": seconds], in: nil, in: .page) { result in
      switch result {
      case .success(let text): print(text as! String); exit(0)
      case .failure(let error): fail("\(error)")
      }
    }
  }
}

func fail(_ reason: String) -> Never {
  FileHandle.standardError.write(Data("scroll: \(reason)\n".utf8))
  exit(1)
}

@MainActor
func open() {
  // No frame is drawn then, so there is nothing to measure.
  if CGDisplayIsAsleep(CGMainDisplayID()) != 0 {
    fail("the display is asleep. Unlock the computer and measure again.")
  }
  DispatchQueue.main.asyncAfter(deadline: .now() + seconds + 30) {
    fail("the page drew no frames in time. Is its window visible?")
  }
  let app = NSApplication.shared
  // No icon in the Dock, and the program the person is in keeps the keyboard.
  app.setActivationPolicy(.accessory)
  let page = Page()
  let window = NSWindow(
    contentRect: page.view.frame, styleMask: [.titled], backing: .buffered, defer: false)
  window.title = "Mirno: measuring how the table scrolls"
  // The system draws a covered window less often, so it stays in front for these seconds.
  window.level = .floating
  window.contentView = page.view
  window.orderFrontRegardless()
  page.view.navigationDelegate = page
  page.view.load(URLRequest(url: address))
  app.run()
}

MainActor.assumeIsolated { open() }
