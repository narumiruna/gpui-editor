import Foundation

struct ProbeError: LocalizedError {
    let message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
}

struct Point: Equatable {
    let x: Int
    let y: Int

    func fits(width: Int, height: Int) -> Bool {
        x >= 0 && y >= 0 && x < width && y < height
    }
}

struct Region: Equatable {
    let origin: Point
    let width: Int
    let height: Int

    func fits(width windowWidth: Int, height windowHeight: Int) -> Bool {
        origin.fits(width: windowWidth, height: windowHeight)
            && width > 0 && height > 0
            && width <= windowWidth - origin.x && height <= windowHeight - origin.y
    }
}

enum Action: Equatable {
    case key(UInt16, character: UInt16)
    case click(Point)
}

enum Scenario: String, CaseIterable {
    case proseKey = "prose-key"
    case codeEntry = "code-entry"
    case codeKey = "code-key"
    case codePreview = "code-preview"
    case latexEntry = "latex-entry"
    case latexKey = "latex-key"
    case latexPreview = "latex-preview"

    var needsPoint: Bool { self == .codePreview || self == .latexEntry || self == .latexPreview }

    func actions(at point: Point?) throws -> [Action] {
        switch self {
        case .proseKey, .codeKey, .latexKey:
            return zip([18, 19, 20, 21, 23, 22, 26, 28, 25, 29], "1234567890".utf16)
                .map { .key($0.0, character: $0.1) }
        case .codeEntry:
            return [.key(50, character: 96)]
        case .codePreview, .latexEntry, .latexPreview:
            guard let point else { throw ProbeError("This case needs a click point.") }
            return [.click(point)]
        }
    }
}

struct RunOptions {
    static let usage = """
        Usage: latency --isolated-desktop /absolute/gpui-editor /absolute/fixture.md CASE X,Y,W,H [X,Y]
        Cases: \(Scenario.allCases.map(\.rawValue).joined(separator: ", ")).
        Region and click coordinates use window points from the top left. Click points are required
        only for code-preview, latex-entry, and latex-preview. Use only on a verified isolated macOS desktop.
        """

    let editor: URL
    let fixture: URL
    let scenario: Scenario
    let region: Region
    let point: Point?

    init(_ args: [String]) throws {
        guard (5...6).contains(args.count), args[0] == "--isolated-desktop",
            args[1].hasPrefix("/"), args[2].hasPrefix("/"),
            let scenario = Scenario(rawValue: args[3]),
            let crop = Self.coordinates(args[4], count: 4),
            (8...512).contains(crop[2]), (8...512).contains(crop[3]),
            scenario.needsPoint == (args.count == 6)
        else { throw ProbeError(Self.usage) }
        editor = URL(fileURLWithPath: args[1]).resolvingSymlinksInPath()
        fixture = URL(fileURLWithPath: args[2])
        self.scenario = scenario
        region = Region(origin: Point(x: crop[0], y: crop[1]), width: crop[2], height: crop[3])
        if args.count == 6 {
            guard let click = Self.coordinates(args[5], count: 2) else {
                throw ProbeError(Self.usage)
            }
            point = Point(x: click[0], y: click[1])
        } else {
            point = nil
        }
    }

    private static func coordinates(_ value: String, count: Int) -> [Int]? {
        let fields = value.split(separator: ",", omittingEmptySubsequences: false)
        let numbers = fields.compactMap { Int($0) }
        guard fields.count == count, numbers.count == count,
            numbers.allSatisfy({ (0...4096).contains($0) })
        else { return nil }
        return numbers
    }
}

struct Frame {
    let pixels: [UInt8]
    let requested: UInt64
    let received: UInt64
}

struct Timing: Equatable {
    let elapsedMS: Double
    let captureMS: Double
}

enum SampleStatus: String, Encodable {
    case candidate
    case unstableBaseline = "unstable_baseline"
    case noChange = "no_change"
    case ambiguous
    case interrupted
}

struct Detector {
    private let baseline: [UInt8]
    private let posted: UInt64
    private let deadline: UInt64
    private var first: Frame?
    private var sawFrame = false
    private(set) var ambiguous = false

    init(baseline: [UInt8], posted: UInt64, deadline: UInt64) {
        self.baseline = baseline
        self.posted = posted
        self.deadline = deadline
    }

    var unresolved: SampleStatus { ambiguous || first != nil || !sawFrame ? .ambiguous : .noChange }

    mutating func observe(_ frame: Frame) -> Timing? {
        guard !ambiguous else { return nil }
        guard frame.pixels.count == baseline.count, posted <= frame.requested,
            frame.requested <= frame.received, frame.received <= deadline
        else {
            ambiguous = true
            return nil
        }
        sawFrame = true
        if let first {
            guard first.pixels == frame.pixels, first.received <= frame.requested else {
                ambiguous = true
                return nil
            }
            return Timing(
                elapsedMS: milliseconds(first.received - posted),
                captureMS: milliseconds(first.received - first.requested))
        }
        if frame.pixels != baseline { first = frame }
        return nil
    }
}

func milliseconds(_ nanoseconds: UInt64) -> Double { Double(nanoseconds) / 1_000_000 }

func monotonicNow() -> UInt64 { DispatchTime.now().uptimeNanoseconds }

@MainActor
func measureFrameChange(
    capture: () async throws -> Frame,
    post: () throws -> UInt64,
    now: () -> UInt64 = monotonicNow,
    pause: (UInt64) async throws -> Void = { try await Task.sleep(nanoseconds: $0) }
) async throws -> (SampleStatus, Timing?) {
    let baseline = try await capture()
    try await pause(40_000_000)
    let settled = try await capture()
    guard !baseline.pixels.isEmpty, baseline.pixels == settled.pixels else { return (.unstableBaseline, nil) }
    let posted = try post()
    let deadline = posted + 1_500_000_000
    var detector = Detector(baseline: baseline.pixels, posted: posted, deadline: deadline)
    while now() < deadline {
        if let timing = detector.observe(try await capture()) { return (.candidate, timing) }
        if detector.ambiguous { return (.ambiguous, nil) }
        try await pause(20_000_000)
    }
    return (detector.unresolved, nil)
}

@MainActor
func measureSequence(_ actions: [Action], sample: (Int, Action) async throws -> SampleStatus) async rethrows -> Bool {
    for (index, action) in actions.enumerated() {
        if try await sample(index, action) != .candidate { return false }
    }
    return true
}
