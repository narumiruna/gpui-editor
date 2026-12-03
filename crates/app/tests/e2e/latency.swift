import AppKit
import CoreGraphics
import Darwin
import Foundation

private struct Sample: Encodable {
    let scenario: String
    let sample: Int
    let status: SampleStatus
    let elapsedMS: Double?
    let captureMS: Double?
}

@main
@MainActor
enum Latency {
    static func main() async {
        let arguments = Array(CommandLine.arguments.dropFirst())
        if arguments == ["--help"] { print(RunOptions.usage); return }
        do {
            let options = try RunOptions(arguments)
            try await run(options)
        } catch {
            report((error as? ProbeError)?.message ?? "The latency run failed before it could finish.")
            exit(EXIT_FAILURE)
        }
    }

    private static func run(_ options: RunOptions) async throws {
        guard CGSessionCopyCurrentDictionary() != nil,
            CGPreflightPostEventAccess(), CGPreflightScreenCaptureAccess()
        else { throw ProbeError("A WindowServer session and existing input and screen capture approvals are required. Nothing was launched.") }
        let files = FileManager.default
        guard options.editor.lastPathComponent == "gpui-editor",
            files.isExecutableFile(atPath: options.editor.path),
            try options.editor.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile == true
        else { throw ProbeError("Use the locally built gpui-editor executable.") }
        let fixture = try loadFixture(options.fixture)
        let root = try privateDirectory()
        let child = Process()
        defer { cleanup(child, root: root) }
        let home = root.appendingPathComponent("home", isDirectory: true)
        let workspace = root.appendingPathComponent("workspace", isDirectory: true)
        let ready = root.appendingPathComponent("ready")
        for folder in [home, workspace] {
            try files.createDirectory(at: folder, withIntermediateDirectories: false)
        }
        try fixture.write(to: workspace.appendingPathComponent("latency.md"), options: .withoutOverwriting)
        child.executableURL = options.editor
        child.currentDirectoryURL = workspace
        var environment = ProcessInfo.processInfo.environment
        environment["HOME"] = home.path
        environment["CFFIXED_USER_HOME"] = home.path
        child.environment = environment
        child.standardInput = FileHandle.nullDevice
        child.standardOutput = FileHandle.nullDevice
        child.standardError = FileHandle.nullDevice
        try child.run()

        report("Open the test workspace: \(workspace.path)")
        report("Open latency.md and prepare \(options.scenario.rawValue). Create \(ready.path), then refocus the test window within 120 seconds.")
        let deadline = monotonicNow() + 120_000_000_000
        while child.isRunning && monotonicNow() < deadline {
            if files.fileExists(atPath: ready.path),
                NSWorkspace.shared.frontmostApplication?.processIdentifier == child.processIdentifier
            {
                let window = try await WindowProbe.lock(child, options: options)
                report("Test window: \(window.sizeDescription)")
                let complete = try await measure(options, window: window)
                report("Review the visible result, then close the test editor without saving. The tool will stop it after 120 seconds.")
                let reviewDeadline = monotonicNow() + 120_000_000_000
                while child.isRunning && monotonicNow() < reviewDeadline {
                    try await Task.sleep(nanoseconds: 150_000_000)
                }
                guard complete else { throw ProbeError("The run did not produce all the expected candidate samples.") }
                return
            }
            try await Task.sleep(nanoseconds: 75_000_000)
        }
        throw ProbeError("The test editor closed or was not made ready in time. No input was sent.")
    }

    private static func measure(_ options: RunOptions, window: WindowProbe) async throws -> Bool {
        try await measureSequence(options.scenario.actions(at: options.point)) { index, action in
            let status: SampleStatus
            let timing: Timing?
            do {
                (status, timing) = try await measureFrameChange(capture: window.capture, post: { try window.post(action) })
            } catch {
                try output(options.scenario, index: index, status: .interrupted, timing: nil)
                throw error
            }
            try output(options.scenario, index: index, status: status, timing: timing)
            return status
        }
    }

    private static func output(_ scenario: Scenario, index: Int, status: SampleStatus, timing: Timing?) throws {
        let sample = Sample(scenario: scenario.rawValue, sample: index + 1, status: status,
            elapsedMS: timing?.elapsedMS, captureMS: timing?.captureMS)
        var row = try JSONEncoder().encode(sample)
        row.append(10)
        try FileHandle.standardOutput.write(contentsOf: row)
    }
}

private func report(_ text: String) {
    try? FileHandle.standardError.write(contentsOf: Data((text + "\n").utf8))
}

private func privateDirectory() throws -> URL {
    var template = Array("/private/tmp/gpui-writing-latency.XXXXXX".utf8CString)
    let path = template.withUnsafeMutableBufferPointer { buffer in
        mkdtemp(buffer.baseAddress!).map { String(cString: $0) }
    }
    guard let path else { throw ProbeError("Could not create a private test directory.") }
    return URL(fileURLWithPath: path, isDirectory: true)
}

private func loadFixture(_ url: URL) throws -> Data {
    let descriptor = open(url.path, O_RDONLY | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK)
    guard descriptor >= 0 else { throw ProbeError("Could not open the generated test fixture.") }
    let file = FileHandle(fileDescriptor: descriptor, closeOnDealloc: true)
    let limit = 1_048_576
    var metadata = stat()
    guard fstat(descriptor, &metadata) == 0, (metadata.st_mode & S_IFMT) == S_IFREG,
        (1...Int64(limit)).contains(metadata.st_size), let data = try file.read(upToCount: limit + 1),
        data.count <= limit, let text = String(data: data, encoding: .utf8),
        text.hasPrefix("# Block editing\n\nControl paragraph.\n\nCode entry\n\n"),
        text.contains("\nLeave code here.\n\n$$\nx^2\n$$\n\nLeave formula here.\n")
    else { throw ProbeError("Use the small or long start fixture generated by fixture.rs.") }
    return data
}

private func cleanup(_ child: Process, root: URL) {
    if child.isRunning {
        child.terminate()
        let deadline = monotonicNow() + 1_000_000_000
        while child.isRunning && monotonicNow() < deadline { Thread.sleep(forTimeInterval: 0.02) }
    }
    if child.isRunning {
        report("The test editor is still running. Close it before removing \(root.path).")
    } else {
        do { try FileManager.default.removeItem(at: root) }
        catch { report("Could not remove \(root.path).") }
    }
}
