import AppKit
import ApplicationServices
import Foundation

// iPad brightness on the Mac side (Shared/MediaControls.swift): the value the
// iPad reports, the slider that sets it, and the Mac's brightness keys while
// the pointer is on that iPad's virtual display.

/// One session's iPad brightness. Exists only while the receiver's hello
/// carried `brightness` (it takes `brightness` messages then), so nothing here
/// runs against a receiver that doesn't support it.
@MainActor
final class BrightnessState: ObservableObject {
    nonisolated let id = UUID()
    @Published private(set) var value: Double
    /// The session's virtual display, 0 when it has none (yet).
    let displayID: () -> CGDirectDisplayID
    private let transmit: (Double) -> Void

    private var lastSent = Date.distantPast
    private var pending: DispatchWorkItem?
    private var lastLocalChange = Date.distantPast

    /// At most ~30 messages/s while dragging; the last value always goes out.
    private static let sendInterval = 1.0 / 30.0
    /// The iPad echoes brightness it changed itself; an echo arriving while
    /// the user is still dragging would make the slider jump back.
    private static let echoHold = 0.5

    init(value: Double, displayID: @escaping () -> CGDirectDisplayID,
         transmit: @escaping (Double) -> Void) {
        self.value = Self.clamp(value)
        self.displayID = displayID
        self.transmit = transmit
        BrightnessKeys.shared.register(self)
    }

    deinit {
        BrightnessKeys.shared.unregister(id)
    }

    nonisolated static func clamp(_ v: Double) -> Double { v.isFinite ? min(max(v, 0), 1) : 0 }

    /// The iPad reported its brightness (hello or a `brightness` message).
    func receive(_ v: Double) {
        guard Date().timeIntervalSince(lastLocalChange) > Self.echoHold else { return }
        value = Self.clamp(v)
    }

    /// The slider moved.
    func userSet(_ v: Double) {
        value = Self.clamp(v)
        lastLocalChange = Date()
        sendThrottled()
    }

    /// A brightness key press.
    func step(_ delta: Double) {
        value = Self.clamp(value + delta)
        lastLocalChange = Date()
        sendThrottled()
    }

    /// The session ended or lost brightness support: stop taking keys.
    func invalidate() {
        pending?.cancel()
        pending = nil
        BrightnessKeys.shared.unregister(id)
    }

    private func sendThrottled() {
        let elapsed = Date().timeIntervalSince(lastSent)
        if elapsed >= Self.sendInterval {
            pending?.cancel()
            pending = nil
            sendNow()
        } else if pending == nil {
            let work = DispatchWorkItem { [weak self] in
                MainActor.assumeIsolated {
                    self?.pending = nil
                    self?.sendNow()
                }
            }
            pending = work
            DispatchQueue.main.asyncAfter(deadline: .now() + (Self.sendInterval - elapsed), execute: work)
        }
    }

    private func sendNow() {
        lastSent = Date()
        transmit(value)
        // Diagnostics: at most one line a second while it changes.
        if lastSent.timeIntervalSince(lastSendLog) > 1 {
            lastSendLog = lastSent
            Log.info("brightness: sent \(String(format: "%.2f", value)) to the iPad")
        }
    }
    private var lastSendLog = Date.distantPast
}

/// The Mac's brightness keys, routed to an iPad while the pointer is on its
/// display. One active event tap serves every session; it exists only while
/// some session has brightness support.
final class BrightnessKeys {
    static let shared = BrightnessKeys()

    private struct Entry {
        weak var state: BrightnessState?
    }

    private let lock = NSLock()
    private var entries: [UUID: Entry] = [:]
    // Main thread only.
    private var tap: CFMachPort?
    private var source: CFRunLoopSource?
    private var loggedTapFailure = false

    private static let systemDefinedType: UInt32 = 14       // NX_SYSDEFINED
    private static let auxControlSubtype: Int16 = 8         // aux control buttons
    private static let keyBrightnessUp = 2                  // NX_KEYTYPE_BRIGHTNESS_UP
    private static let keyBrightnessDown = 3                // NX_KEYTYPE_BRIGHTNESS_DOWN

    @MainActor
    func register(_ state: BrightnessState) {
        lock.lock()
        entries[state.id] = Entry(state: state)
        lock.unlock()
        reconcile()
    }

    /// Any thread: a session's state can deinit anywhere.
    func unregister(_ id: UUID) {
        lock.lock()
        let removed = entries.removeValue(forKey: id) != nil
        lock.unlock()
        if removed { DispatchQueue.main.async { self.reconcile() } }
    }

    private func reconcile() {
        lock.lock()
        let wanted = entries.values.contains { $0.state != nil }
        lock.unlock()
        if wanted, tap == nil {
            installTap()
        } else if !wanted, tap != nil {
            removeTap()
        }
    }

    private func installTap() {
        let mask = CGEventMask(1) << CGEventMask(Self.systemDefinedType)
        // Active (not listen-only) so a handled key can be consumed; macOS
        // asks for Accessibility permission for that, which the app already
        // holds for injecting touches.
        guard let port = CGEvent.tapCreate(
            tap: .cgSessionEventTap, place: .headInsertEventTap, options: .defaultTap,
            eventsOfInterest: mask, callback: brightnessTapCallback,
            userInfo: Unmanaged.passUnretained(self).toOpaque()) else {
            if !loggedTapFailure {
                loggedTapFailure = true
                Log.info("brightness keys: couldn't create the event tap (Accessibility permission?), the Mac's brightness keys won't reach the iPad")
            }
            return
        }
        let runLoopSource = CFMachPortCreateRunLoopSource(kCFAllocatorDefault, port, 0)
        CFRunLoopAddSource(CFRunLoopGetMain(), runLoopSource, .commonModes)
        CGEvent.tapEnable(tap: port, enable: true)
        tap = port
        source = runLoopSource
        Log.info("brightness keys: event tap installed")
    }

    private func removeTap() {
        if let tap { CGEvent.tapEnable(tap: tap, enable: false) }
        if let source { CFRunLoopRemoveSource(CFRunLoopGetMain(), source, .commonModes) }
        tap = nil
        source = nil
        Log.info("brightness keys: event tap removed")
    }

    /// Runs on the main thread (the tap's source is on the main run loop).
    fileprivate func handle(type: CGEventType, event: CGEvent) -> Unmanaged<CGEvent>? {
        let passThrough = Unmanaged.passUnretained(event)
        if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput {
            // macOS switches a slow or interrupted tap off; keys would just
            // stop working until it is switched back on.
            if let tap { CGEvent.tapEnable(tap: tap, enable: true) }
            return passThrough
        }
        guard type.rawValue == Self.systemDefinedType,
              let ns = NSEvent(cgEvent: event),
              ns.subtype.rawValue == Self.auxControlSubtype else { return passThrough }
        let data1 = ns.data1
        let keyCode = (data1 & 0xFFFF0000) >> 16
        guard keyCode == Self.keyBrightnessUp || keyCode == Self.keyBrightnessDown else {
            return passThrough
        }
        let isDown = ((data1 & 0xFF00) >> 8) == 0xA

        // Only a pointer on an iPad's display takes the key; anywhere else
        // the Mac's own displays behave as always.
        let pointer = event.location
        let target: BrightnessState? = MainActor.assumeIsolated {
            lock.lock()
            let states = entries.values.compactMap(\.state)
            lock.unlock()
            return states.first { state in
                let id = state.displayID()
                return id != 0 && CGDisplayBounds(id).contains(pointer)
            }
        }
        if isDown {
            // Diagnostics (2026-12-03): one line per press says whether the
            // key reached the tap and which display took it.
            let which = target.map { "iPad display \($0.displayID())" } ?? "not an iPad display, passed on"
            Log.info("brightness keys: \(keyCode == Self.keyBrightnessUp ? "up" : "down") at (\(Int(pointer.x)),\(Int(pointer.y))) on \(which)")
        }
        guard let target else { return passThrough }

        if isDown {
            let fine = event.flags.contains(.maskAlternate) && event.flags.contains(.maskShift)
            let size = fine ? MediaControls.fineBrightnessStep : MediaControls.brightnessStep
            MainActor.assumeIsolated {
                target.step(keyCode == Self.keyBrightnessUp ? size : -size)
                BrightnessOSD.show(displayID: target.displayID(), value: target.value)
            }
        }
        return nil   // key up too, so the Mac's own handler never sees half a press
    }
}

private let brightnessTapCallback: CGEventTapCallBack = { _, type, event, refcon in
    guard let refcon else { return Unmanaged.passUnretained(event) }
    let keys = Unmanaged<BrightnessKeys>.fromOpaque(refcon).takeUnretainedValue()
    return keys.handle(type: type, event: event)
}

/// macOS's own brightness overlay, shown on a given display through the
/// private OSDManager. Looked up at run time so nothing links against the
/// private framework; if any piece is missing the overlay is skipped.
enum BrightnessOSD {
    private typealias ShowImage = @convention(c) (
        AnyObject, Selector, Int64, UInt32, UInt32, UInt32, UInt32, UInt32, Bool) -> Void

    private static let imageBrightness: Int64 = 1
    private static let priority: UInt32 = 0x1F4
    private static let fadeMs: UInt32 = 1000
    private static let chiclets: UInt32 = 16

    private static var loggedUnavailable = false
    private static let resolved: (manager: AnyObject, show: ShowImage, selector: Selector)? = {
        _ = dlopen("/System/Library/PrivateFrameworks/OSD.framework/OSD", RTLD_LAZY)
        let selector = NSSelectorFromString(
            "showImage:onDisplayID:priority:msecUntilFade:filledChiclets:totalChiclets:locked:")
        let sharedSel = NSSelectorFromString("sharedManager")
        guard let cls = NSClassFromString("OSDManager") as? NSObject.Type,
              cls.responds(to: sharedSel),
              let manager = cls.perform(sharedSel)?.takeUnretainedValue() as? NSObject,
              manager.responds(to: selector) else { return nil }
        let imp = manager.method(for: selector)
        return (manager, unsafeBitCast(imp, to: ShowImage.self), selector)
    }()

    /// Main thread.
    static func show(displayID: CGDirectDisplayID, value: Double) {
        guard displayID != 0 else { return }
        guard let osd = resolved else {
            if !loggedUnavailable {
                loggedUnavailable = true
                Log.info("brightness: the system overlay (OSDManager) isn't available, skipping it")
            }
            return
        }
        let filled = UInt32((min(max(value, 0), 1) * Double(chiclets)).rounded())
        osd.show(osd.manager, osd.selector, imageBrightness, displayID, priority, fadeMs,
                 filled, chiclets, false)
    }
}
