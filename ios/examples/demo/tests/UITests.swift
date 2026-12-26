// The demo driven the way a person drives it: XCUITest sends these taps,
// drags and key presses through the system, so they take the same way to
// the view as a finger's. `ios/test.sh` runs them.

import XCTest

final class UITests: XCTestCase {
    private var app: XCUIApplication!

    private struct State {
        var selection = "", text = "", sent = "", taps = "", offset = 0.0, size = "", page = CGPoint.zero, clock = ""
    }

    override func setUp() {
        continueAfterFailure = false
        XCUIDevice.shared.orientation = .portrait
        app = XCUIApplication(bundleIdentifier: "dev.secant.demo")
    }

    private func launch(_ screen: String) {
        app.launchArguments = ["-probe", "-screen", screen]
        app.launch()
        XCTAssert(app.staticTexts["state"].waitForExistence(timeout: 20))
    }

    private var state: State {
        let parts = app.staticTexts["state"].label.components(separatedBy: "|")
        guard parts.count == 8 else { return State() }
        let page = parts[6].components(separatedBy: ",").compactMap(Double.init)
        return State(selection: parts[0], text: parts[1], sent: parts[2], taps: parts[3], offset: Double(parts[4]) ?? 0, size: parts[5],
                     page: CGPoint(x: page.first ?? 0, y: page.last ?? 0), clock: parts[7])
    }

    private func wait(_ what: String, _ seconds: Double = 5, file: StaticString = #filePath, line: UInt = #line, until: (State) -> Bool) {
        let end = Date().addingTimeInterval(seconds)
        while Date() < end {
            if until(state) { return }
            usleep(50_000)
        }
        XCTFail("\(what): \(state)", file: file, line: line)
    }

    private func at(_ x: Double, _ y: Double) -> XCUICoordinate {
        app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: x, dy: y))
    }

    private var bottom: Double { app.frame.height }

    /// Tap into the field: it is at a fixed height over the home indicator.
    private func focus() {
        // An iPad's is lower, and so is the field over it.
        at(120, bottom - (app.frame.width > 700 ? 92 : 124)).tap()
        XCTAssert(app.keyboards.firstMatch.waitForExistence(timeout: 10))
        wait("the field has focus") { $0.text != "-" }
        // The first keyboard of a simulator introduces itself.
        if app.buttons["Continue"].exists { app.buttons["Continue"].tap() }
    }

    private func keep(_ name: String) {
        let shot = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }

    private func type(_ keys: String) {
        for key in keys {
            let name = key == " " ? "space" : String(key)
            // A sentence starts with the shift key down: its keys are capitals.
            let names = [name, name.uppercased()]
            let keys = names.map { app.keyboards.keys[$0] } + names.map { app.keyboards.buttons[$0] }
            (keys.first { $0.exists } ?? keys[0]).tap()
        }
    }

    func testTypingCorrectsAndReturnSends() {
        launch("list")
        focus()
        type("teh")
        wait("typed letters arrive") { $0.text.lowercased() == "teh" }
        type(" ")
        wait("the keyboard corrects the word") { $0.text.lowercased() == "the " && $0.selection == "4+0" }
        keep("typed")
        app.keyboards.keys["delete"].tap()
        wait("delete deletes") { $0.text.lowercased() == "the" }
        let go = app.keyboards.buttons["Go"].exists ? app.keyboards.buttons["Go"] : app.keyboards.buttons["go"]
        go.tap()
        wait("return sends and lets go of the field") { $0.sent.lowercased() == "the" && $0.text == "-" }
        XCTAssert(app.keyboards.firstMatch.waitForNonExistence(timeout: 5))
        wait("everything rests") { $0.clock == "resting" }
    }

    func testSpaceBarMovesTheCaret() {
        launch("list")
        focus()
        type("swift")
        wait("typed") { $0.selection == "5+0" }
        let space = app.keyboards.keys["space"].coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        space.press(forDuration: 1, thenDragTo: space.withOffset(CGVector(dx: -40, dy: 0)), withVelocity: .slow, thenHoldForDuration: 0.3)
        wait("the caret moved left") { $0.selection != "5+0" && $0.selection.hasSuffix("+0") }
        XCTAssertEqual(state.text.lowercased(), "swift")
    }

    func testSelectCopyPaste() {
        launch("list")
        focus()
        type("swift")
        wait("typed") { $0.selection == "5+0" }
        // The keyboard's frame leaves out the predictions over it.
        let word = at(50, app.keyboards.firstMatch.frame.minY - 122)
        word.doubleTap()
        wait("a double tap selects the word") { $0.selection == "0+5" }
        XCTAssert(app.menuItems["Copy"].waitForExistence(timeout: 5))
        keep("selected")
        app.menuItems["Copy"].tap()
        app.keyboards.keys["delete"].tap()
        wait("deleted") { $0.text == "" }
        word.tap()
        if !app.menuItems["Paste"].waitForExistence(timeout: 2) { word.tap() }
        XCTAssert(app.menuItems["Paste"].waitForExistence(timeout: 5))
        app.menuItems["Paste"].tap()
        wait("pasted") { $0.text.lowercased() == "swift" }
    }

    func testListScrollsAndRests() {
        launch("list")
        wait("rests before") { $0.clock == "resting" }
        at(200, 600).press(forDuration: 0.02, thenDragTo: at(200, 250), withVelocity: .fast, thenHoldForDuration: 0)
        wait("a throw goes past the finger") { $0.offset > 500 }
        wait("rests after") { $0.clock == "resting" }
        let taps = state.taps
        XCTAssertEqual(taps, "0", "a throw is not a tap")
        at(200, 400).tap()
        wait("a tap is") { $0.taps == "1" }
    }

    /// Not a check: a finger scrolling for eight seconds, for the frame
    /// report the demo writes to its Documents (`ios/README.md`).
    func testMeasureScrolling() {
        app.launchArguments = ["-screen", "list", "-measure", "9"]
        app.launch()
        sleep(2)
        for _ in 0..<4 {
            at(200, 640).press(forDuration: 0.02, thenDragTo: at(200, 240), withVelocity: 600, thenHoldForDuration: 0)
        }
        sleep(4)
    }

    /// The other report `-measure` writes: a native view moved every frame.
    func testMeasureMovingAView() {
        app.launchArguments = ["-screen", "moving", "-measure", "8"]
        app.launch()
        sleep(11)
    }

    func testTouchesReachThePageUnderneath() {
        launch("page")
        let button = app.webViews.buttons.firstMatch
        XCTAssert(button.waitForExistence(timeout: 20))
        button.tap()
        XCTAssert(app.webViews.buttons["Page heard 1"].waitForExistence(timeout: 5))
        let was = button.frame.minY
        at(200, 560).press(forDuration: 0.02, thenDragTo: at(200, 300), withVelocity: .fast, thenHoldForDuration: 0)
        let end = Date().addingTimeInterval(5)
        while button.frame.minY > was - 100, Date() < end { usleep(50_000) }
        XCTAssertLessThan(button.frame.minY, was - 100, "a drag that starts in the page scrolls it")
        XCTAssertEqual(app.webViews.buttons.firstMatch.label, "Page heard 1", "and the bar's touches stay out of it")
        focus()
        keep("page")
    }

    /// What VoiceOver, Voice Control and Switch Control are served: the kit's
    /// controls by name, with their state, pressed without a coordinate.
    func testControlsAreAccessible() {
        launch("list")
        let row = app.buttons["Row 3"]
        XCTAssert(row.waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertGreaterThan(row.frame.height, 40)
        row.tap()
        wait("a row found by its name is tapped") { $0.taps == "1" }
        XCTAssert(app.staticTexts["1 taps"].waitForExistence(timeout: 5), "text says what it now says")
        XCTAssertFalse(app.buttons["Row 400"].exists, "only what is there")

        app.buttons["Go"].tap()
        XCTAssert(app.buttons["Cancel"].exists)
        app.tabs["Type"].exists ? app.tabs["Type"].tap() : app.buttons["Type"].tap()
        let weights = app.switches["Weights"]
        XCTAssert(weights.waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertEqual(weights.value as? String, "1")
        weights.tap()
        let end = Date().addingTimeInterval(5)
        while weights.value as? String != "0", Date() < end { usleep(50_000) }
        XCTAssertEqual(weights.value as? String, "0", "a switch says what it is set to")

        focus()
        type("hi")
        let field = app.descendants(matching: .any).matching(NSPredicate(format: "label == 'Address'")).firstMatch
        XCTAssert(field.waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertEqual((field.value as? String)?.lowercased(), "hi", "the field reads what is typed")
        keep("accessible")
    }

    func testMisspelledWordsAreMarkedAndCorrected() {
        launch("notes")
        at(120, 160).tap()
        XCTAssert(app.keyboards.firstMatch.waitForExistence(timeout: 10))
        if app.buttons["Continue"].exists { app.buttons["Continue"].tap() }
        type("wrogn")
        wait("typed") { $0.text.lowercased() == "wrogn" }
        keep("spelling while typing")
        type(" ")
        wait("nothing corrects it") { $0.text.lowercased() == "wrogn " }
        keep("spelling marked")
        at(45, 138).doubleTap()
        wait("selected") { $0.selection == "0+5" }
        let better = app.menuItems.matching(NSPredicate(format: "label ==[c] 'wrong'")).firstMatch
        XCTAssert(better.waitForExistence(timeout: 5), "the menu offers a better word")
        keep("spelling menu")
        better.tap()
        wait("and puts it in") { $0.text.lowercased() == "wrong " }
        keep("spelling corrected")
    }

    func testRotationAndBackground() {
        launch("list")
        let portrait = state.size
        XCUIDevice.shared.orientation = .landscapeLeft
        wait("follows the new size") { $0.size != portrait && $0.size != "0x0" }
        sleep(1)
        keep("landscape")
        XCUIDevice.shared.press(.home)
        sleep(2)
        app.activate()
        XCUIDevice.shared.orientation = .portrait
        wait("and back") { $0.size == portrait }
        sleep(1)
        keep("after the background")
    }

    // -- the form --------------------------------------------------------

    private func field(_ label: String) -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "label == %@", label)).firstMatch
    }

    private func start(_ label: String) {
        field(label).tap()
        XCTAssert(app.keyboards.firstMatch.waitForExistence(timeout: 10), app.debugDescription)
        wait("\(label) has focus") { $0.text != "-" }
        if app.buttons["Continue"].exists { app.buttons["Continue"].tap() }
    }

    func testNextMovesBetweenFields() {
        launch("form")
        start("Email")
        type("a")
        wait("typed") { $0.text == "a" }
        keep("form email")
        app.keyboards.buttons["Next"].exists ? app.keyboards.buttons["Next"].tap() : app.keyboards.buttons["next"].tap()
        wait("the password is next") { $0.text == "" }
        XCTAssert(app.keyboards.firstMatch.exists, "the keyboard stays")
        type("b")
        wait("typed") { $0.text == "\u{2022}" }
        keep("form password")
    }

    /// With the keyboard on one field of a sign-in, a stand-in is over the
    /// other for AutoFill, and must not take its taps.
    func testATapMovesToTheOtherFieldOfASignIn() {
        launch("form")
        start("Email")
        app.typeText("a")
        field("Password").tap()
        wait("the password is next") { $0.text == "" }
    }

    /// A reader hears that something was typed, and not what.
    func testAPasswordIsNotReadOut() {
        launch("form")
        start("Password")
        for key in ["b", "c"] { app.keyboards.keys[key].tap() }
        wait("typed") { $0.text == "\u{2022}\u{2022}" }
        XCTAssertEqual(field("Password").value as? String, "\u{2022}\u{2022}")
    }

    func testKeysOfAKeyboard() {
        launch("form")
        start("Long")
        app.typeKey(.upArrow, modifierFlags: [])
        app.typeKey(.rightArrow, modifierFlags: [])
        wait("right") { $0.selection == "1+0" }
        app.typeKey(.rightArrow, modifierFlags: [.shift, .option])
        wait("a word more") { $0.selection == "1+2" }
        app.typeKey(.rightArrow, modifierFlags: [.command])
        wait("the line's end") { $0.selection == "106+0" }
        keep("scrolled to the end")
        app.typeKey(.leftArrow, modifierFlags: [.command])
        wait("its start") { $0.selection == "0+0" }
        app.typeKey("a", modifierFlags: [.command])
        wait("all") { $0.selection == "0+106" }
        app.typeKey("c", modifierFlags: [.command])
        app.typeKey(.tab, modifierFlags: [])
        wait("tab goes on") { $0.text.hasPrefix("\u{0645}") }
        app.typeKey("a", modifierFlags: [.command])
        app.typeKey("v", modifierFlags: [.command])
        wait("pasted with no question") { $0.text.hasPrefix("one two") }
        app.typeKey("z", modifierFlags: [.command])
        wait("undone") { $0.text.hasPrefix("\u{0645}") }
        app.typeKey("z", modifierFlags: [.command, .shift])
        wait("redone") { $0.text.hasPrefix("one two") }
        // XCUITest's Delete reaches no app's fields, nor do Home and End.
        app.typeKey("h", modifierFlags: [.control])
        wait("a letter deleted") { $0.text.hasSuffix("sixteen seventee") }
    }

    func testTextReadFromTheRight() {
        launch("form")
        start("Arabic")
        app.typeKey(.upArrow, modifierFlags: [])
        app.typeKey(.leftArrow, modifierFlags: [])
        wait("left goes on in the text") { $0.selection == "1+0" }
        app.typeKey(.rightArrow, modifierFlags: [])
        wait("right goes back") { $0.selection == "0+0" }
        app.typeKey("a", modifierFlags: [.command])
        sleep(1)
        keep("arabic selected")
        app.typeKey(.tab, modifierFlags: [])
        wait("moved") { $0.text.hasPrefix("abc") }
        app.typeKey("a", modifierFlags: [.command])
        sleep(1)
        keep("mixed selected")
    }

    func testAFieldIsNeverCovered() {
        launch("form")
        start("Full name")
        for _ in 0..<6 { app.typeKey(.tab, modifierFlags: []) }
        type("x")
        wait("the last field") { $0.text.lowercased() == "x" }
        sleep(1)
        let last = field("Last")
        XCTAssertLessThan(last.frame.maxY, app.keyboards.firstMatch.frame.minY, "it is over the keyboard")
        keep("last over the keyboard")
    }

    func testAFingerPushesTheKeyboardDown() {
        launch("form")
        start("Email")
        let top = app.keyboards.firstMatch.frame.minY
        at(200, 300).press(forDuration: 0.05, thenDragTo: at(200, bottom - 60), withVelocity: .default, thenHoldForDuration: 0.5)
        XCTAssert(app.keyboards.firstMatch.waitForNonExistence(timeout: 5), "from \(top)")
        wait("and the field lets go") { $0.text == "-" }
    }

    /// The caret, the handles, the loupe, the menu: seen, not measured.
    func testSelectionLooksLikeTheSystems() {
        launch("form")
        start("Message")
        for word in ["swifts", "sleep", "in", "the", "air"] { type(word); type(" ") }
        wait("typed") { $0.text.lowercased().hasPrefix("swifts sleep") }
        keep("caret")
        let words = field("Message").coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 40, dy: 24))
        words.doubleTap()
        wait("a word") { $0.selection == "0+6" }
        sleep(1)
        keep("word selected")
        words.press(forDuration: 1.2, thenDragTo: words.withOffset(CGVector(dx: 90, dy: 0)), withVelocity: .slow, thenHoldForDuration: 1)
        sleep(1)
        keep("after a long press")
        field("Message").tap(withNumberOfTaps: 3, numberOfTouches: 1)
        sleep(1)
        keep("triple")
    }

    /// Containers, tests' names, other names for a voice, actions, and a web
    /// page read between the bar over it and the one under it.
    func testReadersFindTheirWay() {
        launch("list")
        let row = app.buttons["row-3"]
        XCTAssert(row.waitForExistence(timeout: 5), app.debugDescription)
        XCTAssertEqual(row.label, "Row 3")
        let was = row.frame
        at(200, 500).press(forDuration: 0.05, thenDragTo: at(200, 400), withVelocity: .slow, thenHoldForDuration: 0.3)
        wait("row 0 is all under the bar") { $0.offset > 75 && $0.offset < 112 }
        XCTAssertLessThan(row.frame.minY, was.minY - 20, "the frame moves with the row")
        let under = app.buttons["row-0"], bar = app.descendants(matching: .any)["Type"].firstMatch
        XCTAssert(under.exists && bar.isHittable, app.debugDescription)
        XCTAssertFalse(under.isHittable, "the bar is over it")
        launch("page")
        XCTAssert(app.webViews.buttons.firstMatch.waitForExistence(timeout: 20), app.debugDescription)
        let tree = app.debugDescription
        keep("page")
        let text = XCTAttachment(string: tree)
        text.name = "tree"
        text.lifetime = .keepAlways
        add(text)
    }

    /// The page's place and size on screen, its own size, whether it shows,
    /// and what a teardown left.
    private var native: [String] { app.staticTexts["native"].label.components(separatedBy: "|") }

    private func until(_ what: String, _ seconds: Double = 5, file: StaticString = #filePath, line: UInt = #line, _ holds: () -> Bool) {
        let end = Date().addingTimeInterval(seconds)
        while Date() < end {
            if holds() { return }
            usleep(50_000)
        }
        XCTFail("\(what): \(state) \(native)", file: file, line: line)
    }

    /// A finger on a page in a card: up and down it scrolls the page,
    /// sideways it moves the card, a tap is the page's.
    func testACardAndItsPageShareTheirTouches() {
        launch("card")
        let button = app.webViews.buttons.firstMatch
        XCTAssert(button.waitForExistence(timeout: 20))
        button.tap()
        XCTAssert(app.webViews.buttons["Page heard 1"].waitForExistence(timeout: 5), "a tap is the page's")
        let home = state.page
        let was = button.frame.minY
        at(200, 560).press(forDuration: 0.02, thenDragTo: at(200, 330), withVelocity: 800, thenHoldForDuration: 0)
        until("up and down is the page's") { button.frame.minY < was - 100 }
        XCTAssertEqual(state.page, home, "and the card stays")
        sleep(1)
        let scrolled = button.frame.minY

        at(250, 500).press(forDuration: 0.02, thenDragTo: at(190, 500), withVelocity: 100, thenHoldForDuration: 1)
        wait("a short way sideways goes back") { $0.page == home && $0.clock == "resting" }
        XCTAssertEqual(button.frame.minY, scrolled, accuracy: 1, "with the page as it was")
        XCTAssertEqual(app.webViews.buttons.firstMatch.label, "Page heard 1")

        at(300, 500).press(forDuration: 0.02, thenDragTo: at(60, 500), withVelocity: 1200, thenHoldForDuration: 0)
        wait("a throw takes it away") { $0.page.x < home.x - 300 && $0.clock == "resting" }
        until("and UIKit's view with it") { native[0].hasPrefix("-") }
        keep("card gone")
    }

    /// From the edge the swipe back wins, over the page too.
    func testASwipeFromTheEdgeIsSecants() {
        launch("card")
        XCTAssert(app.webViews.buttons.firstMatch.waitForExistence(timeout: 20))
        let home = state.page
        at(3, 400).press(forDuration: 0.02, thenDragTo: at(260, 400), withVelocity: 1000, thenHoldForDuration: 0)
        wait("the screen went away") { $0.page.x > home.x + 300 }
    }

    func testAPlacedViewIsScaledAndCut() {
        launch("shelf")
        until("placed") { native[3] == "shown" }
        XCTAssertEqual(native[1], "180x240", "half as large")
        XCTAssertEqual(native[2], "360x480", "and laid out at its own size")
        XCTAssertEqual(state.page, CGPoint(x: 0, y: 200))
        XCTAssertEqual(native[0], "0,200")
        keep("shelf")
        at(300, 700).press(forDuration: 0.02, thenDragTo: at(300, 600), withVelocity: 300, thenHoldForDuration: 1)
        until("scrolled, both alike") { state.page.y < 150 && state.clock == "resting" && native[0] == "0,\(Int(state.page.y))" }
        keep("shelf scrolled")
    }

    /// The hole that moves up to 22 points a frame is full of the view behind
    /// it, up to the pixel that is half of each.
    func testAMovingHoleAndItsViewStayTogether() {
        app.launchArguments = ["-screen", "moving"]
        app.launch()
        sleep(1)
        var places = Set<Int>(), apart = [CGRect]()
        for _ in 0..<60 {
            let shot = XCUIScreen.main.screenshot()
            guard let red = redBox(shot.image.cgImage!) else { return XCTFail("no view in the hole") }
            let side = Int(160 * shot.image.scale)
            places.insert(Int(red.minX))
            if abs(Int(red.width) - side) <= 2 && abs(Int(red.height) - side) <= 2 { continue }
            if apart.isEmpty {
                let attachment = XCTAttachment(screenshot: shot)
                attachment.lifetime = .keepAlways
                add(attachment)
            }
            apart.append(red)
        }
        // A screenshot is put together at a moment of its own: about one in
        // 200 shows a gap that no recording of the display does (`hole.swift`).
        XCTAssertLessThanOrEqual(apart.count, 2, "\(apart)")
        XCTAssertGreaterThan(places.count, 20, "it moved")
    }

    /// Where pure red is, by a line across its middle and one down it.
    private func redBox(_ image: CGImage) -> CGRect? {
        let (w, h) = (image.width, image.height)
        var bytes = [UInt8](repeating: 0, count: w * h * 4)
        let info = CGImageAlphaInfo.premultipliedLast.rawValue
        CGContext(data: &bytes, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: image.colorSpace!, bitmapInfo: info)!
            .draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
        let isRed = { (x: Int, y: Int) in bytes[(y * w + x) * 4] > 200 && bytes[(y * w + x) * 4 + 1] < 90 }
        for y in stride(from: 0, to: h, by: 40) {
            guard let inside = stride(from: 0, to: w, by: 20).first(where: { isRed($0, y) }) else { continue }
            let across = (0..<w).filter { isRed($0, y) }, down = (0..<h).filter { isRed(inside, $0) }
            return CGRect(x: across[0], y: down[0], width: across.count, height: down.count)
        }
        return nil
    }

    /// A trackpad on an iPad.
    func testAPointerClicksAndScrolls() throws {
        try XCTSkipUnless(XCUIDevice.shared.supportsPointerInteraction, "no pointer on this device")
        launch("list")
        at(200, 400).hover()
        at(200, 400).click()
        wait("a click is a tap") { $0.taps == "1" }
        at(200, 400).scroll(byDeltaX: 0, deltaY: 300)
        wait("two fingers on a trackpad scroll") { $0.offset > 50 }
        wait("and it rests") { $0.clock == "resting" }
        keep("after the pointer")
    }

    func testAStatusBarTapScrollsToTheTop() {
        launch("list")
        at(200, 600).press(forDuration: 0.02, thenDragTo: at(200, 250), withVelocity: .fast, thenHoldForDuration: 0)
        wait("scrolled") { $0.offset > 500 && $0.clock == "resting" }
        at(60, 25).tap()
        wait("a tap on the clock goes back up") { $0.offset == 0 }
    }

    func testViewsThatLeaveAreFreed() {
        app.launchArguments = ["-probe", "-screen", "list", "-churn"]
        app.launch()
        until("counted", 40) { app.staticTexts["native"].exists && native.count == 5 && native[4] != "-" }
        XCTAssertEqual(native[4], "0 of 20", "none is kept alive")
    }

    /// Not a check: UIKit's own scroll view, thrown, caught, pulled past its
    /// end and thrown against it, for `tests/scroll_curve.rs`.
    func testRecordScrolling() {
        record([(600, 250, 1500, 4), (600, 450, 400, 3), (600, 300, 1000, 0), (600, 300, 1000, 4), (300, 600, 3000, 4), (300, 600, 3000, 3)])
    }

    /// The same, pulled past its start by little and much, and let go slowly
    /// and fast; then thrown against it.
    func testRecordBounces() {
        record([
            (300, 400, 100, 2), (300, 600, 200, 2), (300, 800, 400, 2), (300, 700, 3000, 2), (300, 450, 1000, 2),
            (700, 400, 3000, 4), (300, 420, 1200, 3), (300, 600, 3000, 2), (600, 400, 1500, 3), (300, 600, 2000, 3), (300, 600, 4000, 3),
        ])
    }

    private func record(_ swipes: [(from: Double, to: Double, speed: Double, rest: UInt32)]) {
        app.launchArguments = ["-record"]
        app.launch()
        XCTAssert(app.scrollViews["recorder"].waitForExistence(timeout: 20))
        sleep(1)
        for swipe in swipes {
            at(200, swipe.from).press(forDuration: 0, thenDragTo: at(200, swipe.to), withVelocity: XCUIGestureVelocity(swipe.speed), thenHoldForDuration: 0)
            sleep(swipe.rest)
        }
    }
}
