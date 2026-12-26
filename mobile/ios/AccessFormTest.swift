import Foundation

@main enum AccessFormTest {
    static func main() {
        for good in ["1234", "minha senha 2026", "çãé1", String(repeating:"x",count:128)] {
            precondition(AccessForm.code(good,password:true) == "hp:" + good, good)
        }
        for bad in ["", "123", " 1234", "1234 ", "12\n34", "12\u{7f}34", "1234\0", String(repeating:"x",count:129)] {
            precondition(AccessForm.code(bad,password:true) == nil, bad)
        }
        precondition(AccessForm.code(" pairing abc.def\n",password:false) == "abc.def")
        precondition(AccessForm.code("",password:false) == "")
        for bad in ["pw:123456789012", "hp:1234", "a b", String(repeating:"a",count:4096)] {
            precondition(AccessForm.code(bad,password:false) == nil, bad)
        }
        precondition(AccessForm.isPassword("pw:a") && AccessForm.isPassword("hp:a") && !AccessForm.isPassword("abc.def"))
        print("OK computer password, invitation and prefixes")
    }
}
