import AppKit
import CoreGraphics
import ScreenCaptureKit

struct WindowIdentity: Equatable {
    let id: CGWindowID
    let frame: CGRect

    func fits(_ options: RunOptions) -> Bool {
        let bounds = frame.standardized
        guard bounds == frame, bounds.minX.isFinite, bounds.minY.isFinite,
            (1...4096).contains(bounds.width), (1...4096).contains(bounds.height),
            bounds.width * bounds.height <= 8_000_000
        else { return false }
        let width = Int(bounds.width), height = Int(bounds.height)
        return options.region.fits(width: width, height: height)
            && (options.point?.fits(width: width, height: height) ?? true)
    }

    static func identify(in windows: [[String: Any]], owner: pid_t) -> Self? {
        let owned = windows.filter {
            ($0[kCGWindowOwnerPID as String] as? pid_t) == owner
                && ($0[kCGWindowLayer as String] as? Int) == 0
        }
        guard owned.count == 1, let info = owned.first,
            let id = info[kCGWindowNumber as String] as? CGWindowID, id != kCGNullWindowID,
            let bounds = info[kCGWindowBounds as String] as? [String: Any],
            let frame = CGRect(dictionaryRepresentation: bounds as CFDictionary)
        else { return nil }
        return Self(id: id, frame: frame)
    }
}

@MainActor
struct WindowProbe {
    private let process: Process
    private let target: WindowIdentity
    private let filter: SCContentFilter
    private let configuration: SCStreamConfiguration
    private let region: Region

    var sizeDescription: String { "\(configuration.width) × \(configuration.height) points" }

    static func lock(_ child: Process, options: RunOptions) async throws -> WindowProbe {
        guard CGPreflightScreenCaptureAccess(), let target = currentWindow(child), target.fits(options),
            CGDisplayBounds(CGMainDisplayID()).contains(target.frame)
        else {
            throw ProbeError("Use one frontmost test window that fits on the main display and contains the requested region and point.")
        }
        let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
        guard let window = content.windows.first(where: {
            $0.windowID == target.id && $0.owningApplication?.processID == child.processIdentifier
        }), currentWindow(child) == target else {
            throw ProbeError("The frontmost test window changed during setup.")
        }
        let configuration = SCStreamConfiguration()
        configuration.width = Int(target.frame.width)
        configuration.height = Int(target.frame.height)
        configuration.showsCursor = false
        configuration.ignoreShadowsSingleWindow = true
        if #available(macOS 14.2, *) { configuration.includeChildWindows = false }
        return Self(process: child, target: target,
            filter: SCContentFilter(desktopIndependentWindow: window), configuration: configuration,
            region: options.region)
    }

    private static func currentWindow(_ child: Process) -> WindowIdentity? {
        guard child.isRunning, NSWorkspace.shared.frontmostApplication?.processIdentifier == child.processIdentifier,
            let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
                as? [[String: Any]]
        else { return nil }
        return WindowIdentity.identify(in: windows, owner: child.processIdentifier)
    }

    private func requireTarget() throws {
        guard Self.currentWindow(process) == target, CGDisplayBounds(CGMainDisplayID()).contains(target.frame) else {
            throw ProbeError("Stopped: the frontmost test window lost focus, moved, resized, or closed.")
        }
    }

    func capture() async throws -> Frame {
        guard CGPreflightScreenCaptureAccess() else { throw ProbeError("Screen capture permission is no longer available.") }
        try requireTarget()
        let requested = monotonicNow()
        let image = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: configuration)
        let received = monotonicNow()
        try requireTarget()
        guard image.width == configuration.width, image.height == configuration.height,
            let crop = image.cropping(to: CGRect(x: region.origin.x, y: region.origin.y,
                width: region.width, height: region.height)), let pixels = grayscale(crop)
        else { throw ProbeError("The captured window did not match the requested geometry.") }
        return Frame(pixels: pixels, requested: requested, received: received)
    }

    func post(_ action: Action) throws -> UInt64 {
        guard CGPreflightPostEventAccess(), let source = CGEventSource(stateID: .privateState) else {
            throw ProbeError("Synthetic input permission is no longer available.")
        }
        let down: CGEvent?, up: CGEvent?
        switch action {
        case .key(let code, let character):
            down = CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: true)
            up = CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: false)
            var text = character
            down?.keyboardSetUnicodeString(stringLength: 1, unicodeString: &text)
        case .click(let relative):
            let point = CGPoint(x: target.frame.minX + CGFloat(relative.x), y: target.frame.minY + CGFloat(relative.y))
            down = CGEvent(mouseEventSource: source, mouseType: .leftMouseDown, mouseCursorPosition: point, mouseButton: .left)
            up = CGEvent(mouseEventSource: source, mouseType: .leftMouseUp, mouseCursorPosition: point, mouseButton: .left)
            down?.setIntegerValueField(.mouseEventClickState, value: 1)
            up?.setIntegerValueField(.mouseEventClickState, value: 1)
        }
        guard let down, let up else { throw ProbeError("Could not create the test event.") }
        down.flags = []
        up.flags = []
        try requireTarget()
        let posted = monotonicNow()
        down.postToPid(process.processIdentifier)
        up.postToPid(process.processIdentifier)
        return posted
    }
}

private func grayscale(_ image: CGImage) -> [UInt8]? {
    let width = image.width, height = image.height
    var pixels = [UInt8](repeating: 0, count: width * height)
    let success = pixels.withUnsafeMutableBytes { bytes in
        guard let context = CGContext(data: bytes.baseAddress, width: width, height: height,
            bitsPerComponent: 8, bytesPerRow: width, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: 0)
        else { return false }
        context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        return true
    }
    return success ? pixels : nil
}
