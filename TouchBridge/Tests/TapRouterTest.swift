import Foundation

@main struct TapRouterTest {
    static func main() {
        var router = TapRouter()
        func step(_ phase: TouchContact.Phase, _ time: Double, age: Double = 0.1, x: Double = 0.5) -> TapRouter.Output {
            router.route([TouchContact(slot: 0, x: x, y: 0.5, phase: phase)],
                         now: time, pointerAge: age, width: 1024, height: 768)
        }
        precondition(step(.down, 0, age: 3) == .native)
        precondition(step(.up, 0.1) == .native)
        precondition(step(.down, 1, age: 2) == .wait)
        precondition(step(.held, 1.04) == .wait)
        precondition(step(.up, 1.2, age: 2.2) == .click)
        precondition(step(.down, 2) == .wait)
        precondition(step(.cancelled, 2.1) == .discard)
        precondition(step(.down, 3) == .wait)
        precondition(step(.up, 3.6) == .discard)
        precondition(step(.down, 4) == .wait)
        precondition(step(.held, 4.1, x: 0.7) == .native)
        precondition(step(.up, 4.2) == .native)
        precondition(step(.down, 5) == .wait)
        let pair = [TouchContact(slot: 0, x: 0.5, y: 0.5, phase: .held),
                    TouchContact(slot: 1, x: 0.7, y: 0.5, phase: .down)]
        precondition(router.route(pair, now: 5.1, pointerAge: 0.4, width: 1024, height: 768) == .native)
        precondition(step(.up, 5.2) == .native)
        print("Tap routing checks passed")
    }
}
