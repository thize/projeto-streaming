import Foundation
@main enum TextMailboxTest {
    static func main() {
        var box = TextMailbox()
        box.receive("sem autorização")
        precondition(box.pending == nil && box.access == nil)
        box.authorize(true)
        let access = box.access!
        for invalid in ["", "a\0b", String(repeating:"é",count:8193)] {
            precondition(!TextMailbox.valid(invalid))
            box.receive(invalid)
            precondition(box.pending == nil)
        }
        let max = String(repeating:"🙂",count:4096)
        box.receive(max)
        let before = box.pending!
        box.receive(max)
        let after = box.pending!
        precondition(before.id != after.id && box.take(before.id,for:access) == nil)
        precondition(box.take(after.id,for:access) == max)
        precondition(box.take(after.id,for:access) == nil)
        box.receive("antes")
        box.suspend()
        precondition(box.pending == nil && box.access != access)
        box.receive("depois")
        let next = box.pending!
        precondition(box.take(next.id,for:access) == nil && box.pending == next)
        box.authorize(false)
        precondition(box.pending == nil && box.refused && box.access == nil)
        box.authorize(true)
        box.disable()
        box.authorize(true)
        box.receive("tarde")
        precondition(box.disabled && box.access == nil && box.pending == nil)
        print("OK UTF-8, NUL, repeated contents, review, suspend, refusal and local disable")
    }
}
