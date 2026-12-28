import XCTest
import Network

final class CaptureRetirementTests: XCTestCase {
    func testStoppingBeforeHelloDoesNotStrandRestart() {
        let sender = MacSender(transport: .tcp(.hostPort(host: "127.0.0.1", port: 9)),
                               name: "No receiver", mode: .extend)
        let finished = expectation(description: "stop returns even without a stream")
        sender.stop { finished.fulfill() }
        wait(for: [finished], timeout: 1)
    }
}
