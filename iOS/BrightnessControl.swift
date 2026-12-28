import Combine
import UIKit

/// The device side of backlight control (PROTOCOL.md 6.9): sets the screen
/// the app runs on when the sender asks, tells the receiver what the screen
/// does, and gives the device its own level back when the session is over.
/// The rules are in BacklightHold; this is the UIKit part.
@MainActor
final class BrightnessControl {
    private let receiver: StreamReceiver
    private let screen: () -> UIScreen
    private var hold = BacklightHold()
    private var observers: [NSObjectProtocol] = []
    private var connected: AnyCancellable?

    private var now: TimeInterval { ProcessInfo.processInfo.systemUptime }

    /// `screen` names the screen the app's window is on, read each time.
    init(receiver: StreamReceiver, screen: @escaping () -> UIScreen) {
        self.receiver = receiver
        self.screen = screen
        receiver.onBrightnessRequest = { [weak self] level in self?.senderAsked(level) }
        receiver.onBrightnessSessionReplaced = { [weak self] in self?.connectionChanged() }
        connected = receiver.$connected
            .removeDuplicates()
            .filter { !$0 }
            .sink { [weak self] _ in self?.connectionChanged() }
        observers.append(NotificationCenter.default.addObserver(
            forName: UIScreen.brightnessDidChangeNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.screenChanged() }
        })
        receiver.setBrightnessLevel(level)
    }

    private var level: Double { Double(screen().brightness) }

    /// The app is no longer in front: the device's own level, until it is.
    func enteredBackground() { apply(hold.enteredBackground()) }

    func becameActive() { apply(hold.becameActive(screen: level)) }

    /// The session ended for good (lock, quit). Call after the receiver
    /// started closing, so this level is never reported as a new one.
    func sessionEnded() { apply(hold.end()) }

    private func senderAsked(_ requested: Double?) {
        if let requested {
            apply(hold.senderSet(requested, screen: level))
        } else {
            apply(hold.senderAskedForReports())
        }
    }

    private func screenChanged() {
        let level = self.level
        hold.screenChanged(to: level)
        receiver.setBrightnessLevel(level)
    }

    private func connectionChanged() {
        guard let deadline = hold.connectionChanged(now: now) else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + max(0, deadline - now)) { [weak self] in
            guard let self else { return }
            self.apply(self.hold.graceExpired(deadline))
        }
    }

    private func apply(_ requested: Double?) {
        guard let requested else { return }
        screen().brightness = CGFloat(requested)
        // Report what the screen took. The change notification may not
        // follow a change the app made itself.
        receiver.setBrightnessLevel(level)
    }
}
