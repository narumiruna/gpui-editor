import CoreGraphics
import Foundation

@main
@MainActor
struct LatencyTests {
    static func main() async throws {
        try options()
        try windowIdentity()
        try detector()
        try await sampling()
        try await sequence()
        print("Writing latency probe: argument, window selection, and timing tests passed.")
    }

    private static func options() throws {
        let fixed = ["--isolated-desktop", "/build/gpui-editor", "/tmp/fixture.md"]
        let keys = try RunOptions(fixed + ["prose-key", "10,10,120,32"])
        let digits = try keys.scenario.actions(at: keys.point)
        try check(digits.count == 10 && digits.last == .key(29, character: 48), "fixed digit sequence")
        let latex = try RunOptions(fixed + ["latex-preview", "10,10,120,32", "50,50"])
        let click = try latex.scenario.actions(at: latex.point)
        try check(click == [.click(Point(x: 50, y: 50))], "fixed scoped click")
        for args in [
            ["/build/gpui-editor", "/tmp/fixture.md", "prose-key", "10,10,120,32"],
            fixed + ["prose-key", "-1,0,12,12"],
            fixed + ["prose-key", "0,0,0,12"],
            fixed + ["prose-key", "4097,0,12,12"],
            fixed + ["prose-key", "0,0,513,12"],
            fixed + ["prose-key", "0,0,9223372036854775808,12"],
            fixed + ["prose-key", "0,,12,12"],
            fixed + ["prose-key", "0,0,12,12", "0,0"],
            fixed + ["code-preview", "0,0,12,12"],
            fixed + ["latex-entry", "0,0,12,12"],
            fixed + ["latex-entry", "0,0,12,12", "a,5"],
            fixed + ["arbitrary-key", "0,0,12,12"],
        ] {
            try check((try? RunOptions(args)) == nil, "invalid invocation was accepted: \(args)")
        }
    }

    private static func windowIdentity() throws {
        func info(_ owner: Int32, _ id: UInt32, layer: Int = 0) -> [String: Any] {
            [kCGWindowOwnerPID as String: NSNumber(value: owner),
             kCGWindowLayer as String: NSNumber(value: layer),
             kCGWindowNumber as String: NSNumber(value: id),
             kCGWindowBounds as String: ["X": -40, "Y": 120, "Width": 800, "Height": 600]]
        }
        let own = info(123, 4), foreign = info(456, 5), shadow = info(123, 6, layer: 8)
        let target = WindowIdentity.identify(in: [foreign, own, shadow], owner: 123)
        try check(target?.id == 4, "only the owned normal window can be selected")
        try check(WindowIdentity.identify(in: [foreign], owner: 123) == nil, "foreign window accepted")
        try check(WindowIdentity.identify(in: [own, info(123, 7)], owner: 123) == nil, "two owned windows accepted")
        try check(WindowIdentity.identify(in: [info(123, 0)], owner: 123) == nil, "null window accepted")
        let fixed = ["--isolated-desktop", "/build/gpui-editor", "/tmp/fixture.md", "latex-entry"]
        let inside = try RunOptions(fixed + ["700,500,100,100", "799,599"])
        let outsideCrop = try RunOptions(fixed + ["700,501,100,100", "799,599"])
        let outsideClick = try RunOptions(fixed + ["700,500,100,100", "800,599"])
        try check(target?.fits(inside) == true, "valid window-relative inputs rejected")
        try check(target?.fits(outsideCrop) == false && target?.fits(outsideClick) == false, "off-window input accepted")
        let huge = WindowIdentity(id: 1, frame: CGRect(x: 0, y: 0, width: 4096, height: 4096))
        try check(!huge.fits(inside), "oversize capture accepted")
    }

    private static func detector() throws {
        func frame(_ pixel: UInt8, _ start: UInt64, _ end: UInt64) -> Frame {
            Frame(pixels: [pixel], requested: start * 1_000_000, received: end * 1_000_000)
        }
        var stale = Detector(baseline: [0], posted: 10_000_000, deadline: 40_000_000)
        try check(stale.observe(frame(1, 9, 11)) == nil && stale.unresolved == .ambiguous, "stale capture accepted")
        var detector = Detector(baseline: [0], posted: 10_000_000, deadline: 40_000_000)
        try check(detector.observe(frame(0, 11, 12)) == nil && detector.unresolved == .noChange, "unchanged capture counted")
        try check(detector.observe(frame(1, 20, 24)) == nil, "single changed capture counted")
        let result = detector.observe(frame(1, 25, 28))
        try check(result == Timing(elapsedMS: 14, captureMS: 4), "timing did not use the first of the two matching frames")
        var late = Detector(baseline: [0], posted: 10_000_000, deadline: 20_000_000)
        try check(late.observe(frame(1, 11, 13)) == nil, "first capture unexpectedly resolved")
        try check(late.observe(frame(1, 19, 21)) == nil && late.unresolved == .ambiguous, "late capture resolved")
        for second: UInt8 in [0, 2] {
            var flicker = Detector(baseline: [0], posted: 10_000_000, deadline: 40_000_000)
            try check(flicker.observe(frame(1, 11, 12)) == nil, "initial capture resolved")
            try check(flicker.observe(frame(second, 13, 14)) == nil && flicker.ambiguous, "unconfirmed first change")
            try check(flicker.observe(frame(2, 15, 16)) == nil && flicker.observe(frame(2, 17, 18)) == nil,
                "a later change masked the first unconfirmed change")
        }
    }

    private static func sampling() async throws {
        for scenario in ["stable", "unstable", "no-change", "interrupted", "interrupted-before-post"] {
            var time: UInt64 = 1_000_000_000
            var posts = 0, frames = 0
            let capture: () throws -> Frame = {
                frames += 1
                if (scenario == "interrupted" && frames == 3) || (scenario == "interrupted-before-post" && frames == 2) {
                    throw ProbeError("lost target")
                }
                let changed = (scenario == "unstable" && frames == 2) || (scenario == "stable" && frames > 2)
                let start = time
                time += 5_000_000
                return Frame(pixels: [changed ? 1 : 0], requested: start, received: time)
            }
            do {
                let (status, timing) = try await measureFrameChange(capture: capture, post: {
                    posts += 1
                    return time
                }, now: { time }, pause: { time += $0 })
                switch scenario {
                case "stable":
                    try check(status == .candidate && posts == 1 && frames == 4 && timing?.elapsedMS == 5, "stable change")
                case "unstable":
                    try check(status == .unstableBaseline && posts == 0 && frames == 2, "input sent before a stable baseline")
                case "no-change":
                    try check(status == .noChange && posts == 1, "unchanged window was not reported after timeout")
                default:
                    throw ProbeError("Target failure was ignored.")
                }
            } catch let error as ProbeError where error.message == "lost target" {
                let stoppedAfter = scenario == "interrupted" && posts == 1 && frames == 3
                let stoppedBefore = scenario == "interrupted-before-post" && posts == 0 && frames == 2
                try check(stoppedAfter || stoppedBefore, "sampling continued after the target was lost")
            }
        }
    }

    private static func sequence() async throws {
        let actions = try Scenario.proseKey.actions(at: nil)
        var indices: [Int] = []
        let incomplete = await measureSequence(actions) { index, _ in
            indices.append(index)
            return index == 1 ? .ambiguous : .candidate
        }
        try check(!incomplete && indices == [0, 1], "input continued after an incomplete sample")
        indices.removeAll()
        let complete = await measureSequence(actions) { index, _ in
            indices.append(index)
            return .candidate
        }
        try check(complete && indices == Array(0..<10), "complete run lost samples")
    }

    private static func check(_ condition: @autoclosure () -> Bool, _ message: String) throws {
        guard condition() else { throw ProbeError(message) }
    }
}
