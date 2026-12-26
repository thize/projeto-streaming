import Foundation

@main
struct RegistrationTest {
    static func main() {
        let cancelled = Registration()
        precondition(!cancelled.close())
        precondition(!cancelled.save { fatalError("Write after cancel") })
        let failed = Registration()
        precondition(!failed.save { false })
        precondition(!failed.stored)
        precondition(!failed.close())

        let saved = Registration()
        let writing = DispatchSemaphore(value:0)
        let allowWrite = DispatchSemaphore(value:0)
        let savedResult = DispatchSemaphore(value:0)
        DispatchQueue.global().async {
            precondition(saved.save {
                writing.signal()
                precondition(allowWrite.wait(timeout:.now()+5) == .success)
                return true
            })
            savedResult.signal()
        }
        precondition(writing.wait(timeout:.now()+5) == .success)
        let closing = DispatchSemaphore(value:0)
        let closed = DispatchSemaphore(value:0)
        DispatchQueue.global().async {
            closing.signal()
            precondition(saved.close())
            closed.signal()
        }
        precondition(closing.wait(timeout:.now()+5) == .success)
        precondition(closed.wait(timeout:.now()+0.02) == .timedOut)
        allowWrite.signal()
        precondition(savedResult.wait(timeout:.now()+5) == .success)
        precondition(closed.wait(timeout:.now()+5) == .success)
        precondition(!saved.save { fatalError("Duplicate write") })
        precondition(saved.close() && saved.stored)

        let valid = "-_8." + String(repeating:"A", count:43)
        precondition(Registration.readable(Data(valid.utf8)) == valid)
        for bad in [""," ", "pw:password", "hp:password", valid + "=", valid + ".", String(valid.dropLast()),
                    "." + String(repeating:"A",count:43), "AB."+String(repeating:"A", count:43),
                    "+/8." + String(repeating:"A",count:43), String(repeating:"a",count:4096)+valid] {
            precondition(Registration.readable(Data(bad.utf8)) == nil)
        }
        precondition(Registration.readable(Data([0xff])) == nil)
        print("OK registration cancellation, in-flight write, duplicate, write failure and credential format")
    }
}
