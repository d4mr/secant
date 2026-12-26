// The demo app's Swift half: a window, the Secant view filling it, and two
// views of UIKit's shown through it. Launch arguments pick what it shows:
// `-screen list|page|type|notes|form|moving|busy|card|shelf`, `-focus`,
// `-measure SECONDS`, `-probe` (labels for the tests in `tests/` to read the
// state from), `-churn` (views made, moved, removed and let go), `-record`
// (a scroll view of UIKit's that writes down every touch and where it scrolls).

import UIKit
import UIKit.UIGestureRecognizerSubclass
import WebKit

@main
final class App: UIResponder, UIApplicationDelegate {
    func application(_: UIApplication, didFinishLaunchingWithOptions _: [UIApplication.LaunchOptionsKey: Any]?) -> Bool {
        quitQuietly()
        secant_prewarm()
        return true
    }
}

/// A crash of a test app is a line in its log, not a dialog on the screen of
/// whoever runs the simulator. Errors go to `Documents/errors.txt`,
/// where they outlive a run the tests started.
private func quitQuietly() {
    freopen(NSHomeDirectory() + "/Documents/errors.txt", "w", stderr)
    NSSetUncaughtExceptionHandler { exception in
        fputs("demo: \(exception.name.rawValue): \(exception.reason ?? "")\n\(exception.callStackSymbols.joined(separator: "\n"))\n", stderr)
        fflush(stderr)
        _exit(70)
    }
    for signal in [SIGABRT, SIGSEGV, SIGBUS, SIGILL, SIGTRAP, SIGFPE] {
        Darwin.signal(signal) { number in
            fputs("demo: signal \(number)\n\(Thread.callStackSymbols.joined(separator: "\n"))\n", stderr)
            fflush(stderr)
            _exit(70)
        }
    }
}

final class Scene: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?

    func scene(_ scene: UIScene, willConnectTo _: UISceneSession, options _: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        window.rootViewController = Host()
        window.makeKeyAndVisible()
        self.window = window
    }
}

final class Host: UIViewController {
    private let secant = demo_view()

    override func loadView() {
        view = secant
    }

    /// The first swipe from an edge with a gesture of Secant's is Secant's.
    override var preferredScreenEdgesDeferringSystemGestures: UIRectEdge {
        secant_view_gesture_edges(secant)
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        let page = WKWebView()
        page.loadHTMLString(Self.html, baseURL: nil)
        secant_view_place(secant, "page", page)
        // After the page, so over it: glass sees what is under it.
        secant_view_place(secant, "glass", UIVisualEffectView(effect: UIBlurEffect(style: .systemThinMaterial)))
        let moving = UIView()
        moving.backgroundColor = UIColor(red: 1, green: 0, blue: 0, alpha: 1)
        secant_view_place(secant, "moving", moving)
        secant_view_on_gesture_edges(secant) { [weak self] _ in
            self?.setNeedsUpdateOfScreenEdgesDeferringSystemGestures()
        }

        let arguments = UserDefaults.standard
        if let screen = arguments.string(forKey: "screen") {
            demo_command(secant, screen)
        }
        if CommandLine.arguments.contains("-focus") {
            DispatchQueue.main.asyncAfter(deadline: .now() + 1) { demo_command(self.secant, "focus") }
        }
        if CommandLine.arguments.contains("-probe") {
            probe(page, moving)
        }
        if CommandLine.arguments.contains("-churn") {
            DispatchQueue.main.asyncAfter(deadline: .now() + 1) { self.churn(20) }
        }
        if CommandLine.arguments.contains("-record") {
            let recorder = Recorder(frame: view.bounds)
            recorder.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            view.addSubview(recorder)
        }
        let seconds = arguments.double(forKey: "measure")
        if seconds > 0 {
            // Past the launch, whose frames are not like the rest.
            DispatchQueue.main.asyncAfter(deadline: .now() + 1) { self.measure(seconds) }
        }
    }

    /// What a teardown leaves alive: `views` still there after they left.
    private var views: [Weakly] = []
    private var churned = "-"

    private func churn(_ left: Int) {
        if left == 0 {
            // The last one's wake and its frames are over by then.
            DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [self] in churned = "\(views.filter { $0.view != nil }.count) of \(views.count)" }
            return
        }
        autoreleasepool {
            let other = demo_view()
            views.append(Weakly(view: other))
            other.frame = CGRect(x: 40, y: 200, width: 200, height: 300)
            secant_view_on_places(other) { _, _ in }
            demo_command(other, left % 2 == 0 ? "busy" : "list")
            view.addSubview(other)
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { [self] in
                // Taken out and put back, as a navigation controller does.
                other.removeFromSuperview()
                view.addSubview(other)
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [self] in
                    other.removeFromSuperview()
                    churn(left - 1)
                }
            }
        }
    }

    private func probe(_ page: UIView, _ moving: UIView) {
        let native = UILabel(frame: CGRect(x: 0, y: 12, width: 60, height: 10))
        native.accessibilityIdentifier = "native"
        native.alpha = 0.02
        native.isUserInteractionEnabled = false
        view.addSubview(native)
        let label = UILabel(frame: CGRect(x: 0, y: 0, width: 60, height: 10))
        label.accessibilityIdentifier = "state"
        // Seen by the tests, not by a person.
        label.alpha = 0.02
        label.isUserInteractionEnabled = false
        view.addSubview(label)
        Timer.scheduledTimer(withTimeInterval: 0.1, repeats: true) { [secant, unowned self] _ in
            var line = [CChar](repeating: 0, count: 1024)
            demo_state(secant, &line, line.count)
            label.text = String(cString: line) + "|" + (secant_view_ticking(secant) ? "ticking" : "resting")
            // Where UIKit has the page, its own size, and what was churned.
            let at = page.convert(page.bounds, to: secant), holder = page.superview!
            native.text = "\(Int(at.minX.rounded())),\(Int(at.minY.rounded()))|\(Int(at.width.rounded()))x\(Int(at.height.rounded()))"
                + "|\(Int(page.bounds.width))x\(Int(page.bounds.height))|\(holder.isHidden ? "hidden" : "shown")|\(self.churned)"
        }
    }

    private func measure(_ seconds: Double) {
        secant_view_measure(secant, true)
        DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { [secant] in
            var line = [CChar](repeating: 0, count: 2048)
            _ = secant_view_frame_report(secant, &line, line.count)
            fputs("frames: \(String(cString: line))\nticking: \(secant_view_ticking(secant))\n", stderr)
            fflush(stderr)
        }
    }

    private static let html = """
        <!doctype html><meta name=viewport content="width=device-width,initial-scale=1,viewport-fit=cover">
        <style>
          body { margin: 0; font: 17px/1.5 ui-serif, Georgia, serif; color: #221; background: #fbf7ef }
          header { height: 300px; background: linear-gradient(160deg, #f6b26b, #c2527a 55%, #40306e) }
          main { padding: 20px 22px 260px; min-height: 100vh } h1 { font-size: 30px; line-height: 1.15 }
          button { font: 600 17px system-ui; padding: 12px 18px; border-radius: 12px; border: 0; background: #40306e; color: white }
          .bands div { height: 60px }
        </style>
        <header></header><main><h1>How swifts sleep in the air</h1>
        <button onclick="this.textContent = 'Page heard ' + (window.n = (window.n || 0) + 1)">Tap the page</button>
        <p>A common swift can stay in the air for ten months. It eats there, drinks there, and sleeps there, half its brain at a time.</p>
        <p>At dusk it climbs, to two or three thousand metres, and glides down into the night in long slow circles.</p>
        <div class=bands><div style="background:#e63946"></div><div style="background:#f1c40f"></div><div style="background:#2a9d8f"></div><div style="background:#1d3557"></div></div>
        <p>When it does land, to nest, it goes back to the same hole under the same roof, year after year.</p></main>
        """
}

private struct Weakly {
    weak var view: UIView?
}

/// UIKit's own scrolling, written to `Documents/curve.txt` for
/// `tests/scroll_curve.rs` to scroll by the same touches:
///
///     view WIDTH HEIGHT CONTENT
///     touch TIME ID began|moved|ended|cancelled X Y
///     at TIME OFFSET
private final class Recorder: UIScrollView {
    private var lines: [String] = []
    private var link: CADisplayLink?
    private var last = CGFloat.nan

    override init(frame: CGRect) {
        super.init(frame: frame)
        accessibilityIdentifier = "recorder"
        contentInsetAdjustmentBehavior = .never
        scrollsToTop = false
        backgroundColor = .white
        for i in 0 ..< 100 {
            let band = UIView(frame: CGRect(x: 0, y: CGFloat(i) * 100, width: 600, height: 50))
            band.backgroundColor = UIColor(hue: CGFloat(i % 10) / 10, saturation: 0.5, brightness: 0.9, alpha: 1)
            addSubview(band)
        }
        let watch = Watch()
        watch.hear = { [unowned self] touch, event, phase in
            for sample in event.coalescedTouches(for: touch) ?? [touch] {
                let at = sample.preciseLocation(in: superview)
                let name = sample === event.coalescedTouches(for: touch)?.last || event.coalescedTouches(for: touch) == nil ? phase : "moved"
                lines.append(String(format: "touch %.6f %d %@ %.3f %.3f", sample.timestamp, abs(ObjectIdentifier(touch).hashValue % 100_000), name, at.x, at.y))
            }
        }
        watch.cancelsTouchesInView = false
        watch.delaysTouchesEnded = false
        addGestureRecognizer(watch)
        link = CADisplayLink(target: self, selector: #selector(tick))
        link?.add(to: .main, forMode: .common)
    }

    required init?(coder _: NSCoder) { nil }

    override func layoutSubviews() {
        super.layoutSubviews()
        if contentSize.height != 10000 {
            contentSize = CGSize(width: bounds.width, height: 10000)
        }
    }

    @objc private func tick(_ link: CADisplayLink) {
        if contentOffset.y != last {
            last = contentOffset.y
            lines.append(String(format: "at %.6f %.3f", link.timestamp, last))
        } else if !lines.isEmpty, !isDragging, !isDecelerating {
            let text = "view \(bounds.width) \(bounds.height) 10000\n" + lines.joined(separator: "\n") + "\n"
            try? text.write(toFile: NSHomeDirectory() + "/Documents/curve.txt", atomically: true, encoding: .utf8)
        }
    }

    /// Sees every touch and never wins.
    private final class Watch: UIGestureRecognizer, UIGestureRecognizerDelegate {
        var hear: ((UITouch, UIEvent, String) -> Void)?
        override init(target: Any?, action: Selector?) {
            super.init(target: target, action: action)
            delegate = self
        }
        func gestureRecognizer(_: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith _: UIGestureRecognizer) -> Bool { true }
        override func canBePrevented(by _: UIGestureRecognizer) -> Bool { false }
        override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) { touches.forEach { hear?($0, event, "began") } }
        override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent) { touches.forEach { hear?($0, event, "moved") } }
        override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) {
            touches.forEach { hear?($0, event, "ended") }
            state = .failed
        }
        override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) {
            touches.forEach { hear?($0, event, "cancelled") }
            state = .failed
        }
    }
}
