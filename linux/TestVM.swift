// Headless ARM64 guest for a Linux kernel and a disposable test initramfs.
// No disks, network adapters, directory sharing or input devices.
import Foundation
import Virtualization

final class Monitor: NSObject, VZVirtualMachineDelegate {
    func guestDidStop(_ virtualMachine: VZVirtualMachine) { exit(0) }
    func virtualMachine(_ virtualMachine: VZVirtualMachine, didStopWithError error: Error) {
        print("VM failed", error); exit(1)
    }
}
guard [3,5].contains(CommandLine.arguments.count), VZVirtualMachine.isSupported else { exit(2) }
let config = VZVirtualMachineConfiguration()
config.cpuCount = 2
config.memorySize = 1536 * 1024 * 1024
let loader = VZLinuxBootLoader(kernelURL: URL(fileURLWithPath: CommandLine.arguments[1]))
loader.initialRamdiskURL = URL(fileURLWithPath: CommandLine.arguments[2])
loader.commandLine = "console=hvc0 rdinit=/init panic=1 loglevel=4"
config.bootLoader = loader
config.entropyDevices = [VZVirtioEntropyDeviceConfiguration()]
let serial = VZVirtioConsoleDeviceSerialPortConfiguration()
serial.attachment = VZFileHandleSerialPortAttachment(fileHandleForReading: nil, fileHandleForWriting: .standardOutput)
config.serialPorts = [serial]
if CommandLine.arguments.count == 5 {
    let device = VZVirtioConsoleDeviceConfiguration()
    let port = VZVirtioConsolePortConfiguration()
    port.name = "local.stream.test"
    port.isConsole = false
    port.attachment = VZFileHandleSerialPortAttachment(
        fileHandleForReading: FileHandle(fileDescriptor: Int32(CommandLine.arguments[3])!),
        fileHandleForWriting: FileHandle(fileDescriptor: Int32(CommandLine.arguments[4])!))
    device.ports[1] = port
    config.consoleDevices = [device]
}
do { try config.validate() } catch { print(error); exit(2) }
let machine = VZVirtualMachine(configuration: config)
let monitor = Monitor()
machine.delegate = monitor
machine.start { result in
    if case let .failure(error) = result { print(error); exit(1) }
}
DispatchQueue.main.asyncAfter(deadline: .now() + 180) { print("Guest timeout"); exit(1) }
dispatchMain()
